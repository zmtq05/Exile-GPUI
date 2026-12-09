use std::collections::BTreeMap;

use exile_core::{
    guide::{Conditions, visible_steps},
    ids::GemId,
    progress::Progress,
    state::{GemChoice, SlotState, validate_skill_selection, validate_tree_selection},
};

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
        if reset_progress {
            self.refresh_guide_page_warning();
        }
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
        self.refresh_guide_page_warning();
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
        self.refresh_guide_page_warning();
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

    pub fn register_gear(&mut self, clip: &str) -> Result<(), UiNotice> {
        use exile_core::{
            item_text,
            state::{AddTrackedGearError, MAX_TRACKED_GEAR, TrackedGear},
        };
        let error = |message| UiNotice::new("gear-tracker", message, NoticeLevel::Error);
        if !self.bank.current().writable {
            return Err(read_only());
        }
        let item = item_text::parse(clip, self.pack())
            .map_err(|_| error("클립보드에서 아이템을 읽을 수 없습니다"))?;
        let required_level = item
            .required_level
            .ok_or_else(|| error("아이템에 요구 레벨이 없습니다"))?;
        let name = if item.name.trim().is_empty() {
            item.base.unwrap_or_default()
        } else {
            item.name
        };
        if name.trim().is_empty() {
            return Err(error("아이템 이름을 읽을 수 없습니다"));
        }
        let runtime = self.bank.current_mut();
        runtime
            .state
            .add_tracked_gear(TrackedGear {
                name,
                required_level,
            })
            .map_err(|reason| {
                UiNotice::new(
                    "gear-tracker",
                    match reason {
                        AddTrackedGearError::Duplicate => "이미 등록한 장비입니다".into(),
                        AddTrackedGearError::Full => {
                            format!("장비는 최대 {MAX_TRACKED_GEAR}개까지 등록할 수 있습니다")
                        }
                    },
                    NoticeLevel::Error,
                )
            })?;
        runtime.dirty = true;
        Ok(())
    }

    pub fn remove_gear(&mut self, gear: &exile_core::state::TrackedGear) -> Result<(), UiNotice> {
        let runtime = self.bank.current_mut();
        if !runtime.writable {
            return Err(read_only());
        }
        if let Some(index) = runtime
            .state
            .gear_tracker
            .iter()
            .position(|item| item == gear)
        {
            runtime.dirty |= runtime.state.remove_tracked_gear(index);
        }
        Ok(())
    }

    pub fn prune_ready_gear(&mut self) -> Result<(), UiNotice> {
        let runtime = self.bank.current_mut();
        if !runtime.writable {
            return Err(read_only());
        }
        runtime.dirty |= runtime.state.prune_ready_gear() > 0;
        Ok(())
    }

    pub(crate) fn set_permanent_bonus(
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

    /// Sets the active character's danger for one map mod rule; `None` returns it to global.
    pub(crate) fn set_map_mod_danger(
        &mut self,
        id: &str,
        danger: Option<exile_core::map_info::ModDanger>,
    ) -> Result<bool, UiNotice> {
        let runtime = self.bank.current_mut();
        if !runtime.writable {
            return Err(read_only());
        }
        let dangers = &mut runtime.state.map_mod_dangers;
        let changed = match danger {
            Some(danger) => dangers.insert(id.to_owned(), danger) != Some(danger),
            None => dangers.remove(id).is_some(),
        };
        runtime.dirty |= changed;
        Ok(changed)
    }

    pub fn set_acquired(&mut self, gem: &GemId, acquired: bool) -> Result<(), UiNotice> {
        self.edit_acquisition(|runtime| Ok(set_gem_acquired(runtime, gem, acquired)))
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
