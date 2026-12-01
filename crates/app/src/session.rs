//! GPUI-free session: ordered inputs, Korean name rendering and slot snapshots.
//! Character names stay in slot state and never enter notices or logs.

use std::{
    borrow::Cow,
    collections::BTreeMap,
    ops::Range,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use exile_core::{
    acquire::{BuildPlan, Source},
    datapack::{DataPack, GemColor, is_hideout},
    game::Game,
    guide::{
        Conditions, Guide, Icon, Span, SpanKind, VisibleStep, page, parse_template,
        purchase_marker, render_spans, visible_steps,
    },
    ids::{AreaId, GemId, StepId},
    input::{Action, ActionKey, ActionPhase},
    log::LogEvent,
    patch::{PatchMatch, PatchVersion, compare},
    pob::{Pob, PobError},
    progress::{Progress, ProgressChange, ProgressNotice},
    settings::Settings,
    state::{
        GemChoice, PobRaw, SlotState, initial_skill_selection, initial_tree_selection,
        validate_skill_selection, validate_tree_selection,
    },
    timer::{CampaignClock, CampaignCsv, CampaignTimer, Split, TimerDisplay},
};
use exile_platform::log_reader::LogStatus;

use crate::slots::{
    ImportTarget, ImportToken, ImportedPob, RuntimeSlot, SlotBank, SlotRemoval, SlotSnapshot,
    build_plan, read_only,
};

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

/// 표시 줄. 구매 안내 줄은 실제 단계나 진행 위치를 추가하지 않는다.
#[derive(Debug, Clone, PartialEq)]
pub struct DisplayedLine {
    pub text: Vec<Span>,
    pub sub: Vec<Vec<Span>>,
    pub skipped: bool,
    pub optional: bool,
}

/// 표시 페이지 전체. `step_id`는 페이지 첫 단계, 빈 페이지에서는 저장할 진행 위치다.
#[derive(Debug, Clone, PartialEq)]
pub struct DisplayedStep {
    pub act: u8,
    pub step_id: String,
    pub lines: Vec<DisplayedLine>,
    pub recommended_level: Option<u32>,
    pub area: Option<String>,
}

/// Labels are for display in the slot window only, never for notices or logs.
pub struct SlotSummary {
    pub number: u8,
    pub label: String,
    pub occupied: bool,
    pub writable: bool,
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
        Ok(Session {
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
            last_observed_area: None,
            campaign_timer_enabled: settings.ui.campaign_timer,
            campaign_clock: CampaignClock::default(),
            campaign_since_save: Duration::ZERO,
            campaign_runs: Vec::new(),
        })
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
                                if self.guide_missing() {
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

    /// 표시가 바뀔 수 있는 변경의 세대. 단순 진행도·디버그 갱신과는 구분한다.
    pub(crate) fn guide_page_generation(&self) -> u64 {
        self.guide_page_generation
    }

    fn advance_view(&mut self) {
        self.view_generation = self
            .view_generation
            .checked_add(1)
            .expect("view generation overflow");
        self.guide_page_generation += 1;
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
            self.advance_view();
        }
        Ok(())
    }

    pub(crate) fn campaign_timer_enabled(&self) -> bool {
        self.campaign_timer_enabled
    }

    pub(crate) fn set_campaign_timer_enabled(&mut self, enabled: bool) {
        if !enabled {
            self.stop_campaign_timer();
        }
        self.campaign_timer_enabled = enabled;
    }

    pub(crate) fn campaign_timer_running(&self) -> bool {
        self.campaign_clock.running()
    }

    pub(crate) fn campaign_timer_display(&self) -> Option<TimerDisplay> {
        self.campaign_timer_enabled.then(|| {
            self.active_state()
                .campaign_timer
                .display(self.game(), self.campaign_clock.running())
        })
    }

    pub(crate) fn toggle_campaign_timer(
        &mut self,
        stamp: impl FnOnce() -> String,
    ) -> Result<bool, UiNotice> {
        if !self.campaign_timer_enabled {
            return Ok(false);
        }
        if !self.bank.current().writable {
            return Err(read_only());
        }
        if self.campaign_clock.running() {
            self.stop_campaign_timer();
            return Ok(true);
        }
        if !self.bank.current_mut().state.campaign_timer.start(stamp) {
            return Ok(false);
        }
        self.campaign_clock.start();
        self.mark_campaign_dirty();
        Ok(true)
    }

    pub(crate) fn reset_campaign_timer(&mut self) -> Result<bool, UiNotice> {
        if !self.campaign_timer_enabled {
            return Ok(false);
        }
        if !self.bank.current().writable {
            return Err(read_only());
        }
        self.reset_guide_position();
        self.campaign_clock.stop();
        self.bank.current_mut().state.campaign_timer = CampaignTimer::default();
        self.mark_campaign_dirty();
        Ok(true)
    }

    fn stop_campaign_timer(&mut self) {
        if self.campaign_clock.running() {
            self.campaign_clock.stop();
            self.mark_campaign_dirty();
        }
    }

    fn mark_campaign_dirty(&mut self) {
        self.campaign_since_save = Duration::ZERO;
        self.bank.current_mut().dirty = true;
    }

    pub(crate) fn sample_campaign_timer(
        &mut self,
        now: Instant,
        foreground: bool,
        input_age: Option<Duration>,
    ) -> bool {
        let elapsed = self.campaign_clock.sample(now, foreground, input_age);
        if elapsed.is_zero() {
            return false;
        }
        let game = self.game();
        let timer = &mut self.bank.current_mut().state.campaign_timer;
        let before = timer.display(game, true);
        timer.elapse(elapsed);
        let changed = before != timer.display(game, true);
        self.campaign_since_save += elapsed;
        if self.campaign_since_save >= Duration::from_secs(60) {
            self.mark_campaign_dirty();
            true
        } else {
            changed
        }
    }

    fn campaign_enter_area(&mut self, area: &AreaId) {
        if !self.campaign_clock.running() {
            return;
        }
        let Some(entry) = self.pack.names.areas.get(area) else {
            return;
        };
        let game = self.game();
        let timer = &mut self.bank.current_mut().state.campaign_timer;
        match timer.enter_area(game, entry.act, is_hideout(area)) {
            Split::Unchanged => {}
            Split::Advanced => self.mark_campaign_dirty(),
            Split::Completed => {
                if let Some(csv) = timer.csv(game) {
                    self.campaign_runs.push(csv);
                }
                self.stop_campaign_timer();
            }
        }
    }

    pub(crate) fn take_campaign_runs(&mut self) -> Vec<CampaignCsv> {
        std::mem::take(&mut self.campaign_runs)
    }

    /// Validate every slot before committing a guide replacement.
    pub fn reload_guide(&mut self, guide: Guide) -> Result<(), UiNotice> {
        if self.game() == Game::Poe2 && guide.files.is_empty() {
            self.guide = guide;
            self.advance_view();
            return Ok(());
        }
        let mut notices = Vec::new();
        let mut plans = BTreeMap::new();
        for (&slot, runtime) in &self.bank.entries {
            let build = build_plan(
                &runtime.state,
                runtime.pob.as_ref(),
                &self.pack,
                &guide,
                &mut notices,
            );
            // Every runtime slot already has a position to preserve in an exhausted view.
            if visible_steps(&guide, &runtime.state.conditions, build.as_ref()).is_empty()
                && !RuntimeSlot::has_acquired_guide_offer(&runtime.state, &guide, build.as_ref())
            {
                return Err(UiNotice::new(
                    "guide-reload",
                    "현재 조건에 보이는 가이드 단계가 없습니다",
                    NoticeLevel::Error,
                ));
            }
            plans.insert(slot, build);
        }
        for (slot, build) in plans {
            let runtime = self.bank.entries.get_mut(&slot).expect("validated slot");
            let view = visible_steps(&guide, &runtime.state.conditions, build.as_ref());
            runtime.dirty |=
                RuntimeSlot::relocate_progress(&mut runtime.progress, &view, &mut notices);
            runtime.build = build;
        }
        self.guide = guide;
        self.notices.extend(notices);
        self.advance_view();
        Ok(())
    }

    /// This call is the confirmation boundary; previews must not call it.
    pub fn set_conditions(&mut self, conditions: Conditions) -> Result<(), UiNotice> {
        if !self.bank.current().writable {
            return Err(read_only());
        }
        let runtime = self.bank.current_mut();
        let old = runtime.state.conditions;
        if old == conditions {
            return Ok(());
        }
        let reset_progress = conditions.requires_progress_reset(old);
        runtime.state.conditions = conditions;
        let mut notices = Vec::new();
        let build = reset_progress.then(|| {
            build_plan(
                &runtime.state,
                runtime.pob.as_ref(),
                &self.pack,
                &self.guide,
                &mut notices,
            )
        });
        let active_build = build
            .as_ref()
            .map_or(runtime.build.as_ref(), Option::as_ref);
        let view = visible_steps(&self.guide, &conditions, active_build);
        if view.is_empty() && !self.guide.files.is_empty() {
            runtime.state.conditions = old;
            return Err(UiNotice::new(
                "conditions",
                "현재 조건에 보이는 가이드 단계가 없습니다",
                NoticeLevel::Error,
            ));
        }
        if reset_progress {
            runtime.progress = Progress::start(&view);
            runtime.state.progress = None;
        } else if !view.is_empty() {
            runtime.progress.relocate_after_filter(&self.guide, &view);
        }
        if let Some(build) = build {
            runtime.build = build;
        }
        runtime.dirty = true;
        self.notices.extend(notices);
        self.confirm_edit();
        Ok(())
    }

    /// Reset the current slot's progress, acquired gems, tree stage, and character name,
    /// while preserving its PoB, conditions, skill/tree selections, and gem act/skip choices.
    pub fn reset_progress(&mut self) -> Result<(), UiNotice> {
        if !self.bank.current().writable {
            return Err(read_only());
        }
        let runtime = self.bank.current_mut();
        let old_acquired = std::mem::take(&mut runtime.state.acquired);
        let mut notices = Vec::new();
        let build = build_plan(
            &runtime.state,
            runtime.pob.as_ref(),
            &self.pack,
            &self.guide,
            &mut notices,
        );
        let view = visible_steps(&self.guide, &runtime.state.conditions, build.as_ref());
        if view.is_empty() && !self.guide.files.is_empty() {
            runtime.state.acquired = old_acquired;
            return Err(UiNotice::new(
                "reset-progress",
                "현재 조건에 보이는 가이드 단계가 없습니다",
                NoticeLevel::Error,
            ));
        }
        runtime.state.character_name.clear();
        runtime.state.tree_stage = 0;
        runtime.state.progress = None;
        runtime.progress = Progress::start(&view);
        runtime.build = build;
        runtime.dirty = true;
        self.notices.extend(notices);
        self.confirm_edit();
        Ok(())
    }

    /// Replace acquisition inputs atomically, retaining invalid saved selections
    /// while disabling only PoB planning, as on startup.
    pub fn update_acquisition(
        &mut self,
        skill_set_selection: Vec<bool>,
        gem_choices: BTreeMap<GemId, GemChoice>,
        acquired: Vec<GemId>,
    ) -> Result<(), UiNotice> {
        if !self.bank.current().writable {
            return Err(read_only());
        }
        let runtime = self.bank.current_mut();
        let old_selection =
            std::mem::replace(&mut runtime.state.skill_set_selection, skill_set_selection);
        let old_choices = std::mem::replace(&mut runtime.state.gem_choices, gem_choices);
        let old_acquired = std::mem::replace(&mut runtime.state.acquired, acquired);
        let mut notices = Vec::new();
        let build = build_plan(
            &runtime.state,
            runtime.pob.as_ref(),
            &self.pack,
            &self.guide,
            &mut notices,
        );
        let view = visible_steps(&self.guide, &runtime.state.conditions, build.as_ref());
        if view.is_empty() && !self.guide.files.is_empty() {
            runtime.state.skill_set_selection = old_selection;
            runtime.state.gem_choices = old_choices;
            runtime.state.acquired = old_acquired;
            return Err(UiNotice::empty_acquisition_view());
        }
        let change = (!view.is_empty()).then(|| runtime.progress.relocate(&view));
        runtime.dirty |= runtime.state.skill_set_selection != old_selection
            || runtime.state.gem_choices != old_choices
            || runtime.state.acquired != old_acquired;
        runtime.build = build;
        self.notices.extend(notices);
        if let Some(change) = change {
            self.apply_change(change);
        }
        self.confirm_edit();
        Ok(())
    }

    pub fn set_skill_selected(&mut self, index: usize, selected: bool) -> Result<(), UiNotice> {
        self.edit_acquisition(|runtime| {
            let Some(value) = runtime.state.skill_set_selection.get_mut(index) else {
                return Err(UiNotice::new(
                    "skill-selection",
                    "스킬 세트가 없습니다",
                    NoticeLevel::Error,
                ));
            };
            Ok(EditUndo::Skill {
                index,
                selected: std::mem::replace(value, selected),
            })
        })
    }

    pub fn set_skill_sets_all(&mut self, selected: bool) -> Result<(), UiNotice> {
        let runtime = self.bank.current();
        if !runtime.writable {
            return Err(read_only());
        }
        let pob = runtime.pob.as_ref().ok_or_else(|| {
            UiNotice::new(
                "skill-selection",
                "스킬 세트가 없습니다",
                NoticeLevel::Error,
            )
        })?;
        let selection = &runtime.state.skill_set_selection;
        validate_skill_selection(selection, pob)
            .map_err(|error| UiNotice::new("pob-selection", error, NoticeLevel::Error))?;
        if selection.iter().all(|&value| value == selected) {
            return Ok(());
        }
        let new = vec![selected; selection.len()];
        self.edit_acquisition(|runtime| {
            Ok(EditUndo::SkillSets(std::mem::replace(
                &mut runtime.state.skill_set_selection,
                new,
            )))
        })
    }

    pub fn set_tree_selected(&mut self, index: usize, selected: bool) -> Result<(), UiNotice> {
        self.edit_tree_selection(|selection| {
            let value = selection.get_mut(index)?;
            Some(std::mem::replace(value, selected) != selected)
        })
    }

    pub fn set_trees_all(&mut self, selected: bool) -> Result<(), UiNotice> {
        self.edit_tree_selection(|selection| {
            let changed = selection.iter().any(|&value| value != selected);
            if changed {
                selection.fill(selected);
            }
            Some(changed)
        })
    }

    fn edit_tree_selection(
        &mut self,
        edit: impl FnOnce(&mut [bool]) -> Option<bool>,
    ) -> Result<(), UiNotice> {
        let runtime = self.bank.current_mut();
        if !runtime.writable {
            return Err(read_only());
        }
        let invalid = || {
            UiNotice::new(
                "pob-tree-selection",
                "이 트리를 선택할 수 없습니다",
                NoticeLevel::Error,
            )
        };
        let pob = runtime.pob.as_ref().ok_or_else(invalid)?;
        validate_tree_selection(&runtime.state.tree_selection, pob)
            .map_err(|e| UiNotice::new("pob-tree-selection", e, NoticeLevel::Error))?;
        if edit(&mut runtime.state.tree_selection).ok_or_else(invalid)? {
            runtime.dirty = true;
            self.confirm_edit();
        }
        Ok(())
    }

    pub fn set_tree_stage(&mut self, stage: u32) -> Result<(), UiNotice> {
        let runtime = self.bank.current_mut();
        if !runtime.writable {
            return Err(read_only());
        }
        if runtime.state.tree_stage != stage {
            // 표시 단계만 바뀐다. 슬롯·PoB 세대를 올리거나 가져오기를 취소하지 않는다.
            runtime.state.tree_stage = stage;
            runtime.dirty = true;
        }
        Ok(())
    }

    pub fn set_gem_choice(
        &mut self,
        gem: &GemId,
        choice: Option<GemChoice>,
    ) -> Result<(), UiNotice> {
        if matches!(choice, Some(GemChoice::Act(act)) if !self.guide_acts().any(|n| n == act)) {
            return Err(UiNotice::new(
                "gem-choice",
                "가이드에 없는 막입니다",
                NoticeLevel::Error,
            ));
        }
        self.edit_acquisition(|runtime| {
            let old = match choice {
                Some(choice) => match runtime.state.gem_choices.get_mut(gem) {
                    Some(value) => Some(std::mem::replace(value, choice)),
                    None => runtime.state.gem_choices.insert(gem.clone(), choice),
                },
                None => runtime.state.gem_choices.remove(gem),
            };
            Ok(EditUndo::Choice { gem, choice: old })
        })
    }

    pub fn set_acquired(&mut self, gem: &GemId, acquired: bool) -> Result<(), UiNotice> {
        self.edit_acquisition(|runtime| Ok(set_gem_acquired(runtime, gem, acquired)))
    }

    /// A purchase edits the current slot, not the identity of the request that
    /// owns it. Rebuild/validate/save once, without invalidating its wheel.
    pub(crate) fn acquire_purchases<'a>(
        &mut self,
        gems: impl Iterator<Item = &'a GemId>,
    ) -> Result<(), UiNotice> {
        self.apply_acquisition_edit(true, |runtime| {
            let acquired = &mut runtime.state.acquired;
            let before = acquired.len();
            acquired.extend(gems.cloned());
            Ok(EditUndo::Appended(before))
        })
    }

    pub(crate) fn toggle_purchase(&mut self, gem: &GemId) -> Result<(), UiNotice> {
        self.apply_acquisition_edit(true, |runtime| {
            let checked = runtime.state.acquired.contains(gem);
            Ok(set_gem_acquired(runtime, gem, !checked))
        })
    }

    fn edit_acquisition<'a>(
        &mut self,
        edit: impl FnOnce(&mut RuntimeSlot) -> Result<EditUndo<'a>, UiNotice>,
    ) -> Result<(), UiNotice> {
        self.apply_acquisition_edit(false, edit)?;
        self.advance_view();
        Ok(())
    }

    fn apply_acquisition_edit<'a>(
        &mut self,
        allow_empty: bool,
        edit: impl FnOnce(&mut RuntimeSlot) -> Result<EditUndo<'a>, UiNotice>,
    ) -> Result<(), UiNotice> {
        if !self.bank.current().writable {
            return Err(read_only());
        }
        let runtime = self.bank.current_mut();
        let undo = edit(runtime)?;
        let mut notices = Vec::new();
        let build = build_plan(
            &runtime.state,
            runtime.pob.as_ref(),
            &self.pack,
            &self.guide,
            &mut notices,
        );
        let view = visible_steps(&self.guide, &runtime.state.conditions, build.as_ref());
        if view.is_empty() && !allow_empty && !self.guide.files.is_empty() {
            undo.restore(&mut runtime.state);
            return Err(UiNotice::empty_acquisition_view());
        }
        let change = (!view.is_empty()).then(|| runtime.progress.relocate(&view));
        runtime.build = build;
        runtime.dirty = true;
        self.notices.extend(notices);
        if let Some(change) = change {
            self.apply_change(change);
        } else if !self.guide.files.is_empty() {
            self.notices.push(UiNotice::empty_acquisition_view());
        }
        self.bank.invalidate_import(self.bank.active);
        if allow_empty {
            // 획득함은 현재 구매를 무효화하지 않으면서 가이드 내용은 갱신한다.
            self.guide_page_generation += 1;
        }
        Ok(())
    }

    fn confirm_edit(&mut self) {
        self.bank.invalidate_import(self.bank.active);
        self.advance_view();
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
        }
        self.advance_view();
        Ok(())
    }

    pub fn build_plan(&self) -> Option<&BuildPlan> {
        self.bank.current().build.as_ref()
    }

    pub fn apply_action(&mut self, a: Action, now: u32) {
        match (a.key, a.phase) {
            (ActionKey::GuideNext, ActionPhase::Short) => {
                self.navigate(|progress, view, _| progress.next(view, now));
            }
            (ActionKey::GuidePrev, ActionPhase::Short) => {
                self.navigate(|progress, view, _| progress.prev(view, now));
            }
            (ActionKey::GuideNext, ActionPhase::Long) => {
                self.navigate(|progress, view, _| progress.fast_forward(view));
            }
            (ActionKey::GuidePrev, ActionPhase::Long) => self.reset_guide_position(),
            _ => {}
        }
    }

    fn reset_guide_position(&mut self) {
        self.navigate(|progress, view, _| progress.reset(view));
    }

    pub(crate) fn on_coast(&self) -> bool {
        self.game() == Game::Poe1
            && self
                .last_observed_area
                .as_ref()
                .is_some_and(|area| area.as_str() == "1_1_1")
    }

    pub fn apply_log(&mut self, e: &LogEvent, now: u32) {
        match e {
            LogEvent::AreaGenerated { area, .. } => {
                self.campaign_enter_area(area);
                self.area_generation += 1;
                // An area already saved in this slot is still a live observation.
                match &mut self.last_observed_area {
                    Some(observed) if observed == area => {}
                    Some(observed) => observed.0.clone_from(&area.0),
                    None => self.last_observed_area = Some(area.clone()),
                }
                if self.last_area() == Some(area) {
                    return;
                }
                let lookahead = self.lookahead;
                self.navigate(|progress, view, pack| {
                    progress.on_area(area, now, view, &pack.names.areas, lookahead)
                });
                let runtime = self.bank.current_mut();
                // An empty guide cannot advance, but the observed area still follows the log.
                match &mut runtime.progress.last_area {
                    Some(last) if last == area => {}
                    Some(last) => last.0.clone_from(&area.0),
                    None => runtime.progress.last_area = Some(area.clone()),
                }
                runtime.dirty = true;
            }
            LogEvent::AreaEntered { .. } => {}
            LogEvent::LevelUp { character, .. } => {
                let runtime = self.bank.current_mut();
                if runtime.state.character_name.is_empty() {
                    runtime.state.character_name.clone_from(character);
                    runtime.dirty = true;
                } else if runtime.state.character_name != *character {
                    self.notices.push(UiNotice::new(
                        "different-character",
                        "다른 캐릭터가 레벨업했습니다",
                        NoticeLevel::Info,
                    ));
                }
            }
            LogEvent::WebRoot { patch } => self.apply_start_patch(Some(patch)),
        }
    }

    fn navigate(
        &mut self,
        move_progress: impl FnOnce(&mut Progress, &[VisibleStep<'_>], &DataPack) -> ProgressChange,
    ) {
        let runtime = self.bank.current_mut();
        let view = visible_steps(
            &self.guide,
            &runtime.state.conditions,
            runtime.build.as_ref(),
        );
        if view.is_empty() {
            return;
        }
        let start = Self::display_range(&view, &runtime.progress.display.step).start;
        let mut change = move_progress(&mut runtime.progress, &view, &self.pack);
        if !change.display_changed {
            self.apply_change(change);
            return;
        }

        let destination = Self::display_range(&view, &runtime.progress.display.step).start;
        let old_act = view[start].act;
        let mut act = view[destination].act;
        let acquired = &mut runtime.state.acquired;
        let previous_len = acquired.len();
        if destination > start {
            for line in view[start..destination]
                .iter()
                .flat_map(VisibleStep::acquisition_lines)
                .filter(|line| line.source == Source::Quest)
            {
                if !acquired.contains(&line.gem) {
                    acquired.push(line.gem.clone());
                }
            }
        }

        let plan_changed = acquired.len() != previous_len;
        if plan_changed {
            let mut notices = Vec::new();
            let build = build_plan(
                &runtime.state,
                runtime.pob.as_ref(),
                &self.pack,
                &self.guide,
                &mut notices,
            );
            let view = visible_steps(&self.guide, &runtime.state.conditions, build.as_ref());
            if view.is_empty() {
                notices.push(UiNotice::empty_acquisition_view());
            } else {
                let relocation = runtime.progress.relocate(&view);
                change.max_changed |= relocation.max_changed;
                change.notice = relocation.notice.or(change.notice);
                act = view[Self::display_range(&view, &runtime.progress.display.step).start].act;
            }
            runtime.build = build;
            self.notices.extend(notices);
            self.bank.invalidate_import(self.bank.active);
        }
        if plan_changed || act != old_act {
            self.advance_view();
        } else if destination != start {
            self.guide_page_generation += 1;
        }
        self.apply_change(change);
    }

    pub fn apply_start_patch(&mut self, patch: Option<&str>) {
        let Some(log) = patch else {
            self.patch = PatchState::Unknown;
            return;
        };
        let (Ok(pack_version), Ok(log_version)) = (
            PatchVersion::parse(&self.pack.meta.patch),
            PatchVersion::parse(log),
        ) else {
            self.patch = PatchState::Unknown;
            return;
        };
        self.patch = match compare(self.game(), &pack_version, &log_version) {
            PatchMatch::Same | PatchMatch::HotfixOnly => PatchState::Same,
            PatchMatch::DifferentMinor => PatchState::DifferentMinor {
                pack: self.pack.meta.patch.clone(),
                log: log.to_owned(),
            },
        };
    }

    fn display_range(view: &[VisibleStep<'_>], step: &StepId) -> Range<usize> {
        if view.is_empty() {
            return 0..0;
        }
        let i = view
            .iter()
            .position(|visible| visible.step.id == *step)
            .expect("session positions are relocated before use");
        page(view, i)
    }

    pub(crate) fn displayed_act(&self) -> u8 {
        let runtime = self.bank.current();
        let view = visible_steps(
            &self.guide,
            &runtime.state.conditions,
            runtime.build.as_ref(),
        );
        view.get(Self::display_range(&view, &runtime.progress.display.step).start)
            .map_or(runtime.progress.display.act, |visible| visible.act)
    }

    pub(crate) fn displayed_hint(&self) -> Option<PathBuf> {
        let runtime = self.bank.current();
        let view = visible_steps(
            &self.guide,
            &runtime.state.conditions,
            runtime.build.as_ref(),
        );
        let range = Self::display_range(&view, &runtime.progress.display.step);
        exile_core::guide::view::first_picture_hint(&view[range])
            .and_then(exile_core::guide::schema::hint_pack_path)
            .map(|path| self.pack.dir.join(path))
    }

    pub fn displayed(&self) -> DisplayedStep {
        let runtime = self.bank.current();
        let view = visible_steps(
            &self.guide,
            &runtime.state.conditions,
            runtime.build.as_ref(),
        );
        let range = Self::display_range(&view, &runtime.progress.display.step);
        let steps = &view[range.clone()];
        let first = steps.first();
        let marker = first.and_then(|first| {
            purchase_marker(
                &view,
                runtime.build.as_ref()?,
                &self.pack.names.areas,
                first.act,
            )
        });
        let mut lines = Vec::with_capacity(
            range.len() + usize::from(marker.is_some_and(|i| range.contains(&i))),
        );
        for (index, visible) in range.zip(steps) {
            let step = visible.step;
            let parse = |text: &str| parse_template(text).expect("validated guide template");
            let mut text = render_spans(&parse(&step.text), &step.refs, &self.pack);
            for (n, line) in visible
                .acquisition_lines()
                .filter(|l| l.source == Source::Quest)
                .enumerate()
            {
                let name = self
                    .pack
                    .names
                    .gems
                    .get(&line.gem)
                    .map_or(line.gem.as_str(), |name| name.ko.as_str());
                let color = self
                    .pack
                    .gems
                    .get(&line.gem)
                    .map_or(GemColor::White, |gem| gem.color);
                text.push(Span {
                    kind: SpanKind::Plain,
                    text: if n == 0 { " → " } else { ", " }.into(),
                });
                text.push(Span {
                    kind: SpanKind::Gem(color),
                    text: name.into(),
                });
            }
            let sub = step
                .sub
                .iter()
                .map(|sub| render_spans(&parse(sub), &step.refs, &self.pack))
                .collect();
            lines.push(DisplayedLine {
                text,
                sub,
                skipped: visible.skipped,
                optional: step.when.optionals == Some(true),
            });
            if marker == Some(index) {
                lines.push(DisplayedLine {
                    text: vec![
                        Span {
                            kind: SpanKind::Icon(Icon::Buy),
                            text: String::new(),
                        },
                        Span {
                            kind: SpanKind::Buy,
                            text: "젬 구매".into(),
                        },
                        Span {
                            kind: SpanKind::Key,
                            text: self.omni_label.clone(),
                        },
                        Span {
                            kind: SpanKind::Muted,
                            text: "길게".into(),
                        },
                    ],
                    sub: Vec::new(),
                    skipped: false,
                    optional: false,
                });
            }
        }
        DisplayedStep {
            act: first.map_or(runtime.progress.display.act, |visible| visible.act),
            step_id: first
                .map_or(&runtime.progress.display.step, |visible| &visible.step.id)
                .0
                .clone(),
            lines,
            recommended_level: steps.iter().find_map(|v| v.step.recommended_level),
            area: first
                .and_then(|visible| self.pack.names.areas.get(&visible.page.area))
                .map(|entry| entry.ko.clone()),
        }
    }

    pub fn max_and_display(&self) -> (String, String) {
        (
            self.bank.current().progress.max.step.0.clone(),
            self.bank.current().progress.display.step.0.clone(),
        )
    }

    pub fn patch_state(&self) -> &PatchState {
        &self.patch
    }

    pub fn apply_log_status(&mut self, status: LogStatus) -> bool {
        if self.log_status == status {
            return false;
        }
        match &status {
            LogStatus::Healthy => log::info!("게임 로그를 다시 읽습니다"),
            LogStatus::Unreadable { path, reason, .. } => {
                log::warn!("게임 로그를 읽지 못합니다: {}: {reason}", path.display());
            }
            LogStatus::Stale { path } => {
                log::warn!("게임이 이 로그에 쓰지 않습니다: {}", path.display());
            }
        }
        self.log_status = status;
        true
    }

    pub(crate) fn reset_log_status(&mut self) {
        self.log_status = LogStatus::Healthy;
    }

    pub fn log_status_label(&self) -> &'static str {
        match self.log_status {
            LogStatus::Healthy => "정상",
            LogStatus::Unreadable {
                kind: std::io::ErrorKind::NotFound,
                ..
            } => "파일 없음",
            LogStatus::Unreadable { .. } => "읽기 오류",
            LogStatus::Stale { .. } => "오래된 파일",
        }
    }

    pub fn guide_warning(&self) -> Option<Cow<'static, str>> {
        let (problem, path) = match &self.log_status {
            LogStatus::Unreadable { path, .. } => ("게임 로그를 읽지 못합니다", path),
            LogStatus::Stale { path } => ("게임이 이 로그에 쓰지 않습니다", path),
            LogStatus::Healthy => {
                return matches!(self.patch, PatchState::DifferentMinor { .. })
                    .then_some(Cow::Borrowed("다른 리그 팩"));
            }
        };
        Some(Cow::Owned(format!(
            "{problem}: {}. 가이드가 자동으로 넘어가지 않습니다. [paths] log_file을 확인하세요",
            path.display(),
        )))
    }

    pub fn take_notices(&mut self) -> Vec<UiNotice> {
        std::mem::take(&mut self.notices)
    }

    /// The active slot's last processed area, used for guide progress.
    pub fn last_area(&self) -> Option<&AreaId> {
        self.bank.current().progress.last_area.as_ref()
    }

    pub(crate) fn last_area_for_omni(&self) -> Option<&AreaId> {
        // The live game area outlives slot replacements and progress resets.
        // Use saved slot progress only until this app session observes a log area.
        self.last_observed_area
            .as_ref()
            .or_else(|| self.last_area())
    }

    pub(crate) fn in_town(&self) -> bool {
        self.last_area_for_omni()
            .and_then(|area| self.pack.names.areas.get(area))
            .is_some_and(|area| area.is_town)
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

    fn apply_change(&mut self, change: ProgressChange) {
        self.bank.current_mut().dirty |= change.max_changed || change.display_changed;
        let (key, text) = match change.notice {
            None => return,
            Some(ProgressNotice::StartReached) => ("start-reached", "가이드의 처음입니다".into()),
            Some(ProgressNotice::EndReached) => ("end-reached", "가이드의 마지막입니다".into()),
            Some(ProgressNotice::NoTarget) => {
                ("no-target", "현재 지역의 다음 단계가 없습니다".into())
            }
            Some(ProgressNotice::Relocated) => (
                "relocated",
                format!(
                    "가이드가 바뀌어 {}막 처음으로 옮겼습니다",
                    self.bank.current().progress.display.act
                ),
            ),
        };
        self.notices
            .push(UiNotice::new(key, text, NoticeLevel::Info));
    }
}

fn set_gem_acquired<'a>(runtime: &mut RuntimeSlot, gem: &GemId, acquired: bool) -> EditUndo<'a> {
    let gems = &mut runtime.state.acquired;
    match (gems.iter().position(|value| value == gem), acquired) {
        (None, true) => {
            let before = gems.len();
            gems.push(gem.clone());
            EditUndo::Appended(before)
        }
        (Some(index), false) => EditUndo::Removed {
            index,
            gem: gems.remove(index),
        },
        _ => EditUndo::Unchanged,
    }
}

enum EditUndo<'a> {
    Skill {
        index: usize,
        selected: bool,
    },
    SkillSets(Vec<bool>),
    Choice {
        gem: &'a GemId,
        choice: Option<GemChoice>,
    },
    Appended(usize),
    Removed {
        index: usize,
        gem: GemId,
    },
    Unchanged,
}

impl EditUndo<'_> {
    fn restore(self, state: &mut SlotState) {
        match self {
            Self::Skill { index, selected } => state.skill_set_selection[index] = selected,
            Self::SkillSets(selection) => state.skill_set_selection = selection,
            Self::Choice { gem, choice } => match choice {
                Some(choice) => match state.gem_choices.get_mut(gem) {
                    Some(value) => *value = choice,
                    None => {
                        state.gem_choices.insert(gem.clone(), choice);
                    }
                },
                None => {
                    state.gem_choices.remove(gem);
                }
            },
            Self::Appended(before) => state.acquired.truncate(before),
            Self::Removed { index, gem } => state.acquired.insert(index, gem),
            Self::Unchanged => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exile_core::{
        guide::{guide_files_in, read_guide_files},
        state::Loaded,
    };
    use std::path::Path;

    #[test]
    fn campaign_timer_checkpoints_stay_with_slot_and_reset_only_guide_position() {
        use exile_core::timer::TimerStatus;

        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
        let pack = Arc::new(DataPack::load(&root.join("datapack-mini"), Game::Poe1).unwrap());
        let guide = read_guide_files(&guide_files_in(&root.join("guide/valid"))).unwrap();
        let gem = GemId::from("Metadata/Items/Gems/SkillGemFireball");
        let slots = (1..=2)
            .map(|number| {
                (
                    number,
                    Loaded {
                        value: SlotState {
                            character_name: "FixtureCharacter".into(),
                            acquired: vec![gem.clone()],
                            tree_stage: 3,
                            ..SlotState::default()
                        },
                        writable: true,
                        notices: Vec::new(),
                    },
                )
            })
            .collect();
        let bank = SlotBank::new(slots, 1, &pack, &guide).unwrap();
        let mut session = Session::new(pack, guide, bank, &Settings::default()).unwrap();
        session.set_campaign_timer_enabled(true);
        let guide_start = session.displayed().step_id;
        assert!(
            session
                .toggle_campaign_timer(|| "2026-01-01T00:00:00Z".into())
                .unwrap()
        );
        assert_eq!(session.take_slot_saves()[0].slot, 1);
        let now = Instant::now();
        let sample = |session: &mut Session, seconds| {
            session.sample_campaign_timer(
                now + Duration::from_secs(seconds),
                true,
                Some(Duration::ZERO),
            );
        };
        for second in 0..60 {
            sample(&mut session, second);
        }
        assert!(session.take_slot_saves().is_empty());
        sample(&mut session, 60);
        let saves = session.take_slot_saves();
        assert_eq!(saves[0].slot, 1);
        sample(&mut session, 61);
        session.select_slot(2).unwrap();
        assert_eq!(session.take_slot_saves()[0].slot, 1);
        assert_eq!(session.campaign_timer_display().unwrap().total, 0);
        session.select_slot(1).unwrap();
        let saved = session.campaign_timer_display().unwrap();
        assert_eq!((saved.total, saved.status), (61, TimerStatus::Stopped));
        let town = AreaId::from("1_1_town");
        session.apply_log(
            &LogEvent::AreaGenerated {
                level: 2,
                area: town.clone(),
                seed: None,
            },
            0,
        );
        assert_ne!(session.displayed().step_id, guide_start);
        assert!(session.reset_campaign_timer().unwrap());
        let reset = session.campaign_timer_display().unwrap();
        assert_eq!(
            (reset.total, reset.act, reset.status),
            (0, "1막", TimerStatus::Stopped)
        );
        assert_eq!(
            session.max_and_display(),
            (guide_start.clone(), guide_start)
        );
        assert_eq!(session.last_area(), Some(&town));
        let state = session.active_state();
        assert_eq!(state.character_name, "FixtureCharacter");
        assert_eq!(state.acquired, [gem]);
        assert_eq!(state.tree_stage, 3);
    }

    #[test]
    fn set_tree_stage_saves_and_rejects_read_only() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
        let pack = Arc::new(DataPack::load(&root.join("datapack-mini"), Game::Poe1).unwrap());
        let guide = read_guide_files(&guide_files_in(&root.join("guide/valid"))).unwrap();
        let make_session = |writable| {
            let slots = BTreeMap::from([(
                1,
                Loaded {
                    value: SlotState::default(),
                    writable,
                    notices: Vec::new(),
                },
            )]);
            let bank = SlotBank::new(slots, 1, &pack, &guide).unwrap();
            Session::new(pack.clone(), guide.clone(), bank, &Settings::default()).unwrap()
        };

        let mut writable = make_session(true);
        writable.take_slot_saves();
        writable.set_tree_stage(3).unwrap();
        let saves = writable.take_slot_saves();
        assert_eq!(saves.len(), 1);
        assert_eq!(saves[0].slot, 1);
        let expected = SlotState {
            tree_stage: 3,
            ..writable.active_state().clone()
        };
        assert_eq!(saves[0].bytes, exile_core::state::to_json_bytes(&expected));
        writable.set_tree_stage(3).unwrap();
        assert!(writable.take_slot_saves().is_empty());

        let mut read_only = make_session(false);
        assert!(read_only.set_tree_stage(3).is_err());
        assert_eq!(read_only.active_state().tree_stage, 0);
        assert!(read_only.take_slot_saves().is_empty());
    }
}
