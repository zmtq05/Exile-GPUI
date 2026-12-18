use std::{
    borrow::Cow,
    cell::Ref,
    collections::{BTreeMap, HashMap},
    ops::Range,
    path::PathBuf,
};

use exile_core::{
    DiagnosticKind,
    acquire::Source,
    datapack::{DataPack, GemColor},
    game::Game,
    guide::{
        Guide, Icon, Piece, Span, SpanKind, VisibleStep, check, check::check_with_build, page,
        parse_template, purchase_marker, render_spans, view::page_starts, visible_steps,
    },
    ids::{AreaId, StepId},
    input::{Action, ActionKey, ActionPhase},
    log::LogEvent,
    map_tracker::{AreaKind, classify_area},
    patch::{PatchMatch, PatchVersion, compare},
    progress::{Progress, ProgressChange, ProgressNotice, StepPos},
    xp::{XpStatus, calculate_xp},
};
use exile_platform::log_reader::LogStatus;

use crate::{
    copy::{notice, status},
    slots::{RuntimeSlot, build_plan},
    watch::diagnostics_text,
};

use super::{NoticeLevel, PatchState, Poe2SlotBinding, Session, UiNotice, pob_level::pob_level_up};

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
    pub page_index: usize,
    pub page_count: usize,
    pub guide_label: Option<String>,
    pub lines: Vec<DisplayedLine>,
    pub recommended_level: Option<u32>,
    pub area: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VendorBadgeUpdate {
    Idle,
    WakeAt(u32),
    Animate,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct VendorBadge {
    pub(crate) level: u32,
    pub(crate) opacity: f32,
    pub(crate) update: VendorBadgeUpdate,
}

pub(super) type ParsedTemplates = HashMap<String, Vec<Piece>>;

pub(super) struct CachedDisplay {
    generation: u64,
    position: StepPos,
    step: DisplayedStep,
    hint: Option<PathBuf>,
    target_area: Option<AreaId>,
}

impl Session {
    fn replace_guide(&mut self, guide: Guide) {
        self.guide = guide;
        self.template_cache.get_mut().clear();
    }

    /// Validate every slot before committing a guide replacement.
    pub fn reload_guide(&mut self, guide: Guide) -> Result<(), UiNotice> {
        if self.game() == Game::Poe2 && guide.files.is_empty() {
            self.replace_guide(guide);
            self.refresh_guide_page_warning();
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
            if visible_steps(&guide, &runtime.state.conditions, build.as_ref()).is_empty()
                && !RuntimeSlot::has_acquired_guide_offer(&runtime.state, &guide, build.as_ref())
            {
                return Err(UiNotice::new(
                    "guide-reload",
                    notice::NO_VISIBLE_STEP,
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
        self.replace_guide(guide);
        self.notices.extend(notices);
        self.refresh_guide_page_warning();
        self.advance_view();
        Ok(())
    }

    pub(super) fn refresh_guide_page_warning(&mut self) {
        const KEY: &str = "guide-page-too-long";
        self.notices.retain(|notice| notice.key != KEY);
        let Some(build) = self.build_plan() else {
            return;
        };
        let mut warnings = check_with_build(&self.guide, &self.pack, build);
        warnings.retain(|diagnostic| diagnostic.kind == DiagnosticKind::PageTooLong);
        if warnings.is_empty() {
            return;
        }

        let baseline = check(&self.guide, &self.pack);
        warnings.retain(|warning| {
            !baseline.iter().any(|diagnostic| {
                diagnostic.kind == DiagnosticKind::PageTooLong
                    && diagnostic.file == warning.file
                    && diagnostic.line == warning.line
                    && diagnostic.column == warning.column
            })
        });
        if !warnings.is_empty() {
            self.notices.push(UiNotice::new(
                KEY,
                diagnostics_text(&warnings),
                NoticeLevel::Info,
            ));
        }
    }

    pub fn apply_action(&mut self, a: Action, now: u32) {
        if !self.guide_enabled {
            return;
        }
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

    pub(super) fn reset_guide_position(&mut self) {
        self.navigate(|progress, view, _| progress.reset(view));
    }

    pub(crate) fn on_coast(&self) -> bool {
        self.game() == Game::Poe1
            && self
                .last_observed_area
                .as_ref()
                .is_some_and(|area| area.as_str() == "1_1_1")
    }

    pub(crate) fn search_context(&self) -> exile_core::search_strings::EntryContext<'_> {
        let areas = &self.pack.names.areas;
        exile_core::search_strings::EntryContext {
            current_town: self
                .last_area_for_omni()
                .and_then(|id| areas.get(id))
                .filter(|area| area.is_town)
                .map(|area| area.ko.as_str()),
            level: self.active_state().last_level,
            previous_area: self
                .last_non_town_area
                .as_ref()
                .and_then(|id| areas.get(id))
                .map(|area| area.ko.as_str()),
        }
    }

    pub(crate) fn clear_vendor_alert(&mut self) {
        self.vendor_pending = false;
        self.vendor_visible_at = None;
    }

    pub(crate) fn vendor_badge(&self, now: u32) -> Option<VendorBadge> {
        if !self.guide_enabled {
            return None;
        }
        let level = self.vendor_level?;
        let shown = self.vendor_visible_at?;
        let badge = |opacity, update| VendorBadge {
            level,
            opacity,
            update,
        };
        if self.vendor_alert == exile_core::settings::VendorAlert::LevelUp {
            let elapsed = now.wrapping_sub(shown);
            match elapsed {
                0..3_000 => Some(badge(
                    1.,
                    VendorBadgeUpdate::WakeAt(shown.wrapping_add(3_000)),
                )),
                3_000..4_000 => Some(badge(
                    (4_000 - elapsed) as f32 / 1_000.,
                    VendorBadgeUpdate::Animate,
                )),
                _ => None,
            }
        } else {
            Some(badge(1., VendorBadgeUpdate::Idle))
        }
    }

    pub(crate) fn set_guide_xp_penalty_enabled(&mut self, enabled: bool) -> bool {
        let changed = self.guide_xp_penalty_enabled != enabled;
        self.guide_xp_penalty_enabled = enabled;
        changed
    }

    pub fn xp_status(&self) -> Option<XpStatus> {
        if !self.guide_xp_penalty_enabled {
            return None;
        }
        let next_area_level = self
            .cached_display()
            .target_area
            .as_ref()
            .and_then(|area| self.pack.names.areas.get(area)?.level);
        calculate_xp(
            self.game(),
            self.active_state().last_level?,
            self.current_area_level?,
            self.current_area_safe,
            next_area_level,
        )
    }

    fn poe2_log_binding_matches(&self, name: &str) -> bool {
        match self.poe2_log_identity.known.get(name) {
            Some(Poe2SlotBinding::Unlinked) => false,
            Some(Poe2SlotBinding::BoundTo { slot, epoch }) => {
                *slot == self.bank.active && self.bank.epoch(*slot) == Some(*epoch)
            }
            None => true,
        }
    }

    fn observe_poe2_level(&mut self, character: &str, new_start: bool) -> bool {
        let bound = self.active_state().character_name.as_str();
        let will_bind = bound.is_empty();
        if new_start {
            if !will_bind {
                let previous = bound.to_owned();
                let slot = self.bank.active;
                let epoch = self.bank.epoch(slot).expect("active slot exists");
                self.poe2_log_identity
                    .known
                    .entry(previous)
                    .or_insert(Poe2SlotBinding::BoundTo { slot, epoch });
            }
            self.poe2_log_identity
                .known
                .insert(character.to_owned(), Poe2SlotBinding::Unlinked);
        } else {
            if self.poe2_log_identity.known.is_empty()
                || self.current_area_level.is_none()
                || self.current_area_safe
                || self
                    .last_observed_area
                    .as_ref()
                    .is_none_or(|area| !self.pack.names.areas.contains_key(area))
            {
                return false;
            }
            // Level notices do not say whether the name belongs to this client.
            if !will_bind
                && character != bound
                && !self.poe2_log_identity.known.contains_key(character)
            {
                return false;
            }
        }
        self.poe2_log_identity.observed = Some(character.to_owned());
        self.pending_character
            .take_if(|pending| pending.name != character);
        !new_start
    }

    fn active_slot_tracks(&self, character: Option<&str>) -> bool {
        let bound = &self.active_state().character_name;
        match character {
            Some(name) => {
                name == bound
                    && self.poe2_log_binding_matches(name)
                    && self
                        .pending_character
                        .as_ref()
                        .is_none_or(|pending| pending.name != name)
            }
            None => {
                self.pending_character.is_none()
                    && !self.change_character_on_level
                    && (!self.awaiting_start_level || bound.is_empty())
                    && self
                        .poe2_log_identity
                        .observed
                        .as_deref()
                        .is_none_or(|name| name == bound && self.poe2_log_binding_matches(name))
            }
        }
    }

    fn poe2_has_unnamed_reward_owner(&self) -> bool {
        if self.poe2_log_identity.observed.is_some() || self.poe2_log_identity.known.is_empty() {
            return true;
        }
        let bound = &self.active_state().character_name;
        self.poe2_log_identity.known.len() == 1
            && self.poe2_log_identity.known.contains_key(bound)
            && self.poe2_log_binding_matches(bound)
    }

    fn has_unlinked_poe2_character(&self) -> bool {
        self.poe2_log_identity
            .known
            .values()
            .any(|binding| matches!(binding, Poe2SlotBinding::Unlinked))
    }

    fn track_active_guide_area(&mut self, area: &AreaId, now: u32) {
        if self.last_area() == Some(area) {
            return;
        }
        let lookahead = self.lookahead;
        self.navigate(|progress, view, pack| {
            progress.on_area(area, now, view, &pack.names.areas, lookahead)
        });
        let runtime = self.bank.current_mut();
        match &mut runtime.progress.last_area {
            Some(last) if last == area => {}
            Some(last) => last.0.clone_from(&area.0),
            None => runtime.progress.last_area = Some(area.clone()),
        }
        runtime.dirty = true;
    }

    pub fn apply_log(&mut self, e: &LogEvent, now: u32) {
        match e {
            LogEvent::AreaGenerated { area, level, .. } => {
                self.area_generation += 1;
                // Area events have no character identity. Only the first level notice
                // in the starting zone can supersede an existing binding.
                self.awaiting_start_level = self.guide_enabled
                    && matches!(
                        (self.game(), area.as_str()),
                        (Game::Poe1, "1_1_1") | (Game::Poe2, "G1_1")
                    );
                let kind = classify_area(self.game(), area, &self.pack.names, false);
                self.current_area_level = Some(*level);
                self.current_area_safe = matches!(kind, AreaKind::Town | AreaKind::Hideout);
                match &mut self.last_observed_area {
                    Some(observed) if observed == area => {}
                    Some(observed) => observed.0.clone_from(&area.0),
                    None => self.last_observed_area = Some(area.clone()),
                }
                if !self
                    .pack
                    .names
                    .areas
                    .get(area)
                    .is_some_and(|area| area.is_town)
                    && self.last_non_town_area.as_ref() != Some(area)
                {
                    self.last_non_town_area = Some(area.clone());
                }
                if !self.guide_enabled {
                    return;
                }
                let slot_follows =
                    self.active_slot_tracks(None) && !self.has_unlinked_poe2_character();
                if slot_follows {
                    self.campaign_enter_area(area);
                }
                if self.vendor_pending && kind == AreaKind::Town {
                    self.vendor_pending = false;
                    self.vendor_visible_at = Some(now);
                } else if !matches!(kind, AreaKind::Town | AreaKind::Hideout) {
                    self.vendor_visible_at = None;
                }
                if slot_follows {
                    self.track_active_guide_area(area, now);
                }
            }
            LogEvent::AreaEntered { .. } | LogEvent::NpcDialogue { .. } => {}
            LogEvent::PlayerDeath => {}
            LogEvent::PermanentReward {
                character,
                kind,
                delta,
                gained,
            } => {
                if self.game() == Game::Poe2
                    && self.active_slot_tracks(character.as_deref())
                    && (character.is_some() || self.poe2_has_unnamed_reward_owner())
                    && let Some(area) = &self.last_observed_area
                    && let Some(bonus) =
                        exile_core::permanent_bonuses::match_reward(area.as_str(), *kind, *delta)
                {
                    let _ = self.set_permanent_bonus(bonus.id, *gained);
                }
            }
            LogEvent::LevelUp { character, level } => {
                let new_start = std::mem::take(&mut self.awaiting_start_level)
                    && self.guide_enabled
                    && matches!(*level, 1 | 2);
                let manual = std::mem::take(&mut self.change_character_on_level)
                    && self.bank.current().writable;
                if manual
                    && let Some((&slot, _)) = self.bank.entries.iter().find(|(slot, runtime)| {
                        **slot != self.bank.active && runtime.state.character_name == *character
                    })
                {
                    let epoch = self.bank.epoch(slot).expect("existing slot");
                    self.poe2_log_identity
                        .known
                        .entry(character.clone())
                        .or_insert(Poe2SlotBinding::BoundTo { slot, epoch });
                    self.poe2_log_identity.observed = Some(character.clone());
                    self.notices.push(UiNotice::new(
                        "character-already-linked",
                        format!(
                            "이미 {slot}번 빌드에 연결된 캐릭터입니다. {}에서 그 빌드를 선택하세요",
                            crate::copy::feature::GUIDE_SELECT
                        ),
                        NoticeLevel::Info,
                    ));
                    return;
                }
                if new_start || manual {
                    self.pending_character = None;
                }
                let confirmed_area =
                    self.game() == Game::Poe2 && self.observe_poe2_level(character, new_start);
                if manual {
                    self.other_characters.clear();
                    self.clear_vendor_alert();
                    self.bind_character(character, *level);
                }
                if let Some(pending) = self
                    .pending_character
                    .as_mut()
                    .filter(|pending| pending.name == *character)
                {
                    pending.level = *level;
                    return;
                }
                // A new character on a slot that already has one: leave the slot as it is
                // until the player restarts its build or picks another slot.
                let unbound = self.active_state().character_name.is_empty();
                if new_start && !unbound && !manual {
                    self.offer_new_run(character.clone(), *level);
                    return;
                }
                if unbound && self.game() == Game::Poe2 {
                    self.record_poe2_slot_binding(character, false);
                }
                let binding_matches = self.poe2_log_binding_matches(character);
                let runtime = self.bank.current_mut();
                if !binding_matches || (!unbound && runtime.state.character_name != *character) {
                    if self.other_characters.insert(character.clone()) {
                        self.notices.push(UiNotice::new(
                            "different-character",
                            "다른 캐릭터가 레벨업했습니다",
                            NoticeLevel::Info,
                        ));
                    }
                    return;
                }
                if unbound {
                    runtime.state.character_name.clone_from(character);
                    // A new character must not inherit the previous one's league.
                    runtime.state.last_league = None;
                }
                runtime.state.last_level = Some(*level);
                if let Some(league) = &self.log_league {
                    runtime.state.last_league = Some(league.clone());
                }
                runtime.dirty = true;
                if let Some(notice) = pob_level_up(runtime, &self.pack, *level) {
                    self.notices.push(notice);
                }
                if self.guide_enabled
                    && confirmed_area
                    && self.has_unlinked_poe2_character()
                    && self.active_slot_tracks(None)
                    && let Some(area) = self.last_observed_area.clone()
                {
                    self.track_active_guide_area(&area, now);
                }
                if self.game() == Game::Poe2 {
                    self.vendor_level = Some(*level);
                    if !self.guide_enabled {
                        return;
                    }
                    self.clear_vendor_alert();
                    if *level <= self.vendor_alert_max_level {
                        match self.vendor_alert {
                            exile_core::settings::VendorAlert::Off => {}
                            exile_core::settings::VendorAlert::Town => self.vendor_pending = true,
                            exile_core::settings::VendorAlert::LevelUp => {
                                self.vendor_visible_at = Some(now)
                            }
                        }
                    }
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
        let log_version = patch.and_then(|log| PatchVersion::parse(log).ok());
        self.log_league = log_version
            .as_ref()
            .map(|version| version.league_label(self.game()));
        let (Some(log), Some(log_version), Ok(pack_version)) = (
            patch,
            log_version,
            PatchVersion::parse(&self.pack.meta.patch),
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

    /// The last area event was a hideout (cleared when the log restarts).
    pub(crate) fn in_hideout(&self) -> bool {
        self.last_observed_area
            .as_ref()
            .is_some_and(exile_core::datapack::is_hideout)
    }

    pub(crate) fn displayed_act(&self) -> u8 {
        self.cached_display().step.act
    }

    pub(crate) fn displayed_hint(&self) -> Option<PathBuf> {
        self.cached_display().hint.clone()
    }

    pub fn displayed(&self) -> DisplayedStep {
        self.cached_display().step.clone()
    }

    fn cached_display(&self) -> Ref<'_, CachedDisplay> {
        let generation = self.guide_page_generation;
        let position = &self.bank.current().progress.display;
        let cached = self.display_cache.borrow();
        if cached
            .as_ref()
            .is_some_and(|cached| cached.generation == generation && cached.position == *position)
        {
            let hit = Ref::map(cached, |cached| cached.as_ref().unwrap());
            #[cfg(test)]
            {
                let (step, hint, target_area) = self.build_display();
                assert_eq!(hit.step, step);
                assert_eq!(hit.hint, hint);
                assert_eq!(hit.target_area, target_area);
            }
            return hit;
        }
        drop(cached);
        let (step, hint, target_area) = self.build_display();
        *self.display_cache.borrow_mut() = Some(CachedDisplay {
            generation,
            position: position.clone(),
            step,
            hint,
            target_area,
        });
        Ref::map(self.display_cache.borrow(), |cached| {
            cached.as_ref().unwrap()
        })
    }

    fn build_display(&self) -> (DisplayedStep, Option<PathBuf>, Option<AreaId>) {
        let runtime = self.bank.current();
        let view = visible_steps(
            &self.guide,
            &runtime.state.conditions,
            runtime.build.as_ref(),
        );
        let range = Self::display_range(&view, &runtime.progress.display.step);
        let steps = &view[range.clone()];
        let first = steps.first();
        let act = first.map_or(runtime.progress.display.act, |visible| visible.act);
        let starts: Vec<_> = page_starts(&view)
            .into_iter()
            .filter(|&start| view[start].act == act)
            .collect();
        let page_index = starts
            .iter()
            .position(|&start| start == range.start)
            .unwrap_or(0);
        let guide_label = self
            .guide_slot_summaries()
            .into_iter()
            .find(|slot| slot.number == self.active_slot() && slot.occupied)
            .and_then(|slot| {
                let label = slot
                    .label
                    .strip_suffix(&format!(" | {}막", runtime.progress.display.act))
                    .unwrap_or(&slot.label)
                    .trim();
                (!label.is_empty() && label != "—").then(|| label.to_owned())
            });
        let hint = exile_core::guide::view::first_picture_hint(steps)
            .and_then(exile_core::guide::schema::hint_pack_path)
            .map(|path| self.pack.dir.join(path));
        let mut templates = self.template_cache.borrow_mut();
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
            let mut render = |text: &str| {
                if !templates.contains_key(text) {
                    let pieces = parse_template(text).expect("validated guide template");
                    templates.insert(text.to_owned(), pieces);
                }
                render_spans(&templates[text], &step.refs, &self.pack)
            };
            let mut text = render(&step.text);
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
            let sub = step.sub.iter().map(|sub| render(sub)).collect();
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
        let target_area = steps
            .iter()
            .rev()
            .find_map(|visible| {
                let step = visible.step;
                templates[&step.text]
                    .iter()
                    .rev()
                    .find_map(|piece| match piece {
                        Piece::Slot { name, .. } => step.refs.get(name)?.strip_prefix("area:"),
                        _ => None,
                    })
            })
            .map(AreaId::from);
        let step = DisplayedStep {
            act,
            page_index,
            page_count: starts.len(),
            guide_label,
            step_id: first
                .map_or(&runtime.progress.display.step, |visible| &visible.step.id)
                .0
                .clone(),
            lines,
            recommended_level: steps.iter().find_map(|v| v.step.recommended_level),
            area: first
                .and_then(|visible| self.pack.names.areas.get(&visible.page.area))
                .map(|entry| entry.ko.clone()),
        };
        (step, hint, target_area)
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
        self.log_status = status;
        match self.log_status {
            LogStatus::Healthy => log::info!("게임 로그를 다시 읽습니다"),
            LogStatus::Unreadable { .. } | LogStatus::Stale { .. } => {
                log::warn!("[paths] log_file 상태: {}", self.log_status_label());
            }
        }
        true
    }

    pub(crate) fn reset_log_status(&mut self) {
        self.log_status = LogStatus::Healthy;
        self.last_observed_area = None;
        self.poe2_log_identity.observed = None;
        self.awaiting_start_level = false;
        self.last_non_town_area = None;
        self.vendor_level = None;
        self.current_area_level = None;
        self.current_area_safe = false;
        self.clear_vendor_alert();
    }

    pub(crate) fn log_is_healthy(&self) -> bool {
        matches!(self.log_status, LogStatus::Healthy)
    }

    pub fn log_status_label(&self) -> &'static str {
        match self.log_status {
            LogStatus::Healthy => status::OK,
            LogStatus::Unreadable {
                kind: std::io::ErrorKind::NotFound,
                ..
            } => status::FILE_MISSING,
            LogStatus::Unreadable { .. } => status::READ_ERROR,
            LogStatus::Stale { .. } => "오래된 파일",
        }
    }

    pub fn guide_warning(&self) -> Option<Cow<'static, str>> {
        let warning = match self.log_status {
            LogStatus::Unreadable { .. } => {
                "게임 로그를 읽지 못합니다. 설정 > 고급의 로그 파일을 확인하세요"
            }
            LogStatus::Stale { .. } => {
                "게임 로그가 갱신되지 않습니다. 설정 > 고급의 로그 파일을 확인하세요"
            }
            LogStatus::Healthy => {
                return matches!(self.patch, PatchState::DifferentMinor { .. })
                    .then_some(Cow::Borrowed("다른 리그 팩"));
            }
        };
        Some(Cow::Borrowed(warning))
    }

    /// The active slot's last processed area, used for guide progress.
    pub fn last_area(&self) -> Option<&AreaId> {
        self.bank.current().progress.last_area.as_ref()
    }

    pub(crate) fn last_area_for_omni(&self) -> Option<&AreaId> {
        self.last_observed_area
            .as_ref()
            .or_else(|| self.last_area())
    }

    pub(crate) fn in_town(&self) -> bool {
        self.last_area_for_omni()
            .and_then(|area| self.pack.names.areas.get(area))
            .is_some_and(|area| area.is_town)
    }

    pub(super) fn guide_location_detail(&self) -> Option<String> {
        let display = self.cached_display();
        let step = &display.step;
        step.area
            .as_ref()
            .map(|area| format!("{}막 | 현재 {area}", step.act))
    }

    pub(super) fn apply_change(&mut self, change: ProgressChange) {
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
