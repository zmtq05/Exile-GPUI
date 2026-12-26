use exile_core::{
    guide::{Conditions, visible_steps},
    ids::{GemId, OfferId},
    pob::gems::gem_key,
    progress::Progress,
    state::{GemChoice, SlotState, validate_skill_selection, validate_tree_selection},
};

use crate::copy::notice;
use crate::slots::{RuntimeSlot, build_plan, read_only};

use super::{NoticeLevel, Session, UiNotice};

impl Session {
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
                notice::NO_VISIBLE_STEP,
                NoticeLevel::Error,
            ));
        }
        if reset_progress {
            runtime.state.progress = Progress::start(&view);
        } else if !view.is_empty() {
            runtime
                .state
                .progress
                .relocate_after_filter(&self.guide, &view);
        }
        if let Some(build) = build {
            runtime.build = build;
        }
        runtime.dirty = true;
        self.confirm_login();
        self.notices.extend(notices);
        if reset_progress {
            self.refresh_guide_page_warning();
        }
        self.confirm_edit();
        Ok(())
    }

    /// Reset a slot's progress, permanent bonuses, acquired gems, tree stage, campaign timer, and
    /// character name, while preserving its PoB, conditions, skill/tree selections, and gem act/skip choices.
    /// Resetting the active slot also drops the vendor alert of the previous character's level.
    pub fn reset_progress(&mut self, slot: u8) -> Result<(), UiNotice> {
        let runtime = self.bank.slot_mut(slot)?;
        if !runtime.writable {
            return Err(read_only());
        }
        let old_acquired = std::mem::take(&mut runtime.state.acquired);
        let old_rewards = std::mem::take(&mut runtime.state.claimed_rewards);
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
            runtime.state.claimed_rewards = old_rewards;
            return Err(UiNotice::new(
                "reset-progress",
                notice::NO_VISIBLE_STEP,
                NoticeLevel::Error,
            ));
        }
        runtime.state.character_name.clear();
        runtime.state.last_level = None;
        runtime.state.last_league = None;
        runtime.state.tree_stage = 0;
        runtime.state.permanent_bonuses.clear();
        runtime.state.progress = Progress::start(&view);
        runtime.state.area_hides_guide = false;
        runtime.state.campaign_timer = Default::default();
        runtime.build = build;
        runtime.dirty = true;
        self.notices.extend(notices);
        if slot == self.bank.active {
            self.confirm_login();
            self.stop_campaign_timer();
            self.bank.revoke_auto_select();
            self.resume_guide();
            self.drop_unseen_peek();
            self.clear_vendor_alert();
            self.refresh_guide_page_warning();
        }
        self.bank.invalidate_import(slot);
        self.advance_view();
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
        let runtime = self.bank.current();
        if runtime.writable && runtime.state.gem_choices.get(gem).copied() == choice {
            return Ok(());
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

    pub(crate) fn set_permanent_bonus(
        &mut self,
        id: &'static str,
        gained: bool,
    ) -> Result<(), UiNotice> {
        self.record_permanent_bonus(id, gained)?;
        self.confirm_login();
        Ok(())
    }

    pub(super) fn record_permanent_bonus(
        &mut self,
        id: &'static str,
        gained: bool,
    ) -> Result<(), UiNotice> {
        if self.game() != exile_core::game::Game::Poe2 {
            return Ok(());
        }
        let runtime = self.bank.current_mut();
        if !runtime.writable {
            return Err(read_only());
        }
        use exile_core::permanent_bonuses::BONUSES;

        let bonuses = &mut runtime.state.permanent_bonuses;
        runtime.dirty |= if gained {
            let mut changed = bonuses.insert(id.into());
            if let Some(group) = BONUSES
                .iter()
                .find(|bonus| bonus.id == id)
                .and_then(|bonus| bonus.exclusive_group)
            {
                for other in BONUSES
                    .iter()
                    .filter(|bonus| bonus.id != id && bonus.exclusive_group == Some(group))
                {
                    changed |= bonuses.remove(other.id);
                }
            }
            changed
        } else {
            bonuses.remove(id)
        };
        Ok(())
    }

    pub(crate) fn set_gem_cut_only_eligible(&mut self, only_eligible: bool) -> bool {
        let runtime = self.bank.current_mut();
        if !runtime.writable || runtime.state.gem_cut_only_eligible == only_eligible {
            return false;
        }
        runtime.state.gem_cut_only_eligible = only_eligible;
        runtime.dirty = true;
        true
    }

    fn acquired_index(&self, gem: &GemId) -> Option<usize> {
        let key = gem_key(gem, &self.pack);
        self.active_state()
            .acquired
            .iter()
            .position(|id| gem_key(id, &self.pack) == key)
    }

    pub fn set_acquired(&mut self, gem: &GemId, acquired: bool) -> Result<(), UiNotice> {
        let index = self.acquired_index(gem);
        self.edit_acquisition(|runtime| Ok(set_gem_acquired(runtime, gem, index, acquired)))
    }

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
        let index = self.acquired_index(gem);
        self.apply_acquisition_edit(true, |runtime| {
            Ok(set_gem_acquired(runtime, gem, index, index.is_none()))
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
        let change = (!view.is_empty()).then(|| runtime.state.progress.relocate(&view));
        runtime.build = build;
        runtime.dirty = true;
        self.confirm_login();
        self.notices.extend(notices);
        if let Some(change) = change {
            self.apply_change(change);
        } else if !self.guide.files.is_empty() {
            self.notices.push(UiNotice::empty_acquisition_view());
        }
        self.refresh_guide_page_warning();
        self.bank.invalidate_import(self.bank.active);
        if allow_empty {
            self.guide_page_generation += 1;
        }
        Ok(())
    }

    fn confirm_edit(&mut self) {
        self.bank.invalidate_import(self.bank.active);
        self.advance_view();
    }
}

fn set_gem_acquired<'a>(
    runtime: &mut RuntimeSlot,
    gem: &GemId,
    index: Option<usize>,
    acquired: bool,
) -> EditUndo<'a> {
    let gems = &mut runtime.state.acquired;
    match (index, acquired) {
        (None, true) => {
            let before = gems.len();
            gems.push(gem.clone());
            EditUndo::Appended(before)
        }
        (Some(index), false) => EditUndo::Removed {
            index,
            offer: runtime.state.claimed_rewards.remove(&gems[index]),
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
        offer: Option<OfferId>,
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
            Self::Removed { index, gem, offer } => {
                if let Some(offer) = offer {
                    state.claimed_rewards.insert(gem.clone(), offer);
                }
                state.acquired.insert(index, gem);
            }
            Self::Unchanged => {}
        }
    }
}
