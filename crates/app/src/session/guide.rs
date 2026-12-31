use std::{
    borrow::Cow,
    cell::Ref,
    collections::{BTreeMap, HashMap, HashSet},
    ops::Range,
    path::PathBuf,
};

use exile_core::{
    acquire::{Candidate, Source},
    datapack::{DataPack, GemColor},
    game::Game,
    guide::{
        Guide, Icon, Piece, Span, SpanKind, VisibleStep, check::build_page_warnings, page,
        parse_template, purchase_marker, render_spans, view::page_starts, visible_steps,
    },
    ids::{AreaId, GemId, StepId},
    input::{Action, ActionKey, ActionPhase},
    log::LogEvent,
    map_tracker::{AreaKind, classify_area, hides_act_guide},
    patch::{PatchMatch, PatchVersion, compare},
    progress::{Progress, ProgressChange, ProgressNotice, StepPos},
    xp::{XpStatus, calculate_xp},
};
use exile_platform::log_reader::LogStatus;

use crate::{
    copy::{hotkey, notice, status},
    slots::{RuntimeSlot, build_plan},
    watch::diagnostics_text,
};

use super::{
    GuideState, NoticeLevel, PatchState, Session, UiNotice, VendorNotice, pob_level::pob_level_up,
};

#[derive(Clone, Copy)]
pub(super) struct GuideArea {
    hides_guide: bool,
    in_town: bool,
    pub(super) confirmed: bool,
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
        for (slot, runtime) in self.bank.residents() {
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
            let runtime = self.bank.slot_mut(slot).expect("validated slot");
            let view = visible_steps(&guide, &runtime.state.conditions, build.as_ref());
            let moved = RuntimeSlot::relocate_progress(
                &mut runtime.state.progress,
                &mut runtime.follow_saved_area,
                &view,
                &mut notices,
            );
            runtime.dirty |= runtime.writable && moved;
            runtime.build = build;
        }
        self.replace_guide(guide);
        self.notices.extend(notices);
        self.refresh_guide_page_warning();
        self.advance_view();
        Ok(())
    }

    /// 디스크에서 새로 읽은 `guide`로 가이드를 켠다. 꺼진 동안의 파일 변경은 반영하지 않았으므로
    /// 다시 읽기와 같은 검사를 거친다. 실패하면 가이드는 꺼진 채로 남는다.
    pub(crate) fn enable_guide(&mut self, guide: Guide) -> Result<(), UiNotice> {
        self.reload_guide(guide)?;
        if !self.guide_enabled() {
            self.guide_state = if self.awaiting_slot_selection() {
                GuideState::PickerRequested
            } else {
                GuideState::Running
            };
        }
        self.advance_view();
        Ok(())
    }

    /// 꺼진 동안 캐릭터가 확인돼도 다시 켜면 보류한 슬롯 선택을 요청한다.
    pub(crate) fn disable_guide(&mut self) {
        self.guide_state = if self.awaiting_slot_selection() {
            GuideState::DisabledPendingSelection
        } else {
            GuideState::Disabled
        };
        self.clear_vendor_alert();
        self.set_campaign_timer_enabled(false);
        self.guide_xp_penalty_enabled = false;
        self.advance_view();
    }

    pub(super) fn refresh_guide_page_warning(&mut self) {
        const KEY: &str = "guide-page-too-long";
        self.notices.retain(|notice| notice.key != KEY);
        let Some(build) = self.active_plan() else {
            return;
        };
        let warnings = build_page_warnings(&self.guide, self.game(), build);
        if !warnings.is_empty() {
            self.notices.push(UiNotice::new(
                KEY,
                diagnostics_text(&warnings),
                NoticeLevel::Info,
            ));
        }
    }

    pub fn apply_action(&mut self, a: Action, now: u32) {
        if self.guide_state != GuideState::Running {
            return;
        }
        let moved = match (a.key, a.phase) {
            (ActionKey::GuideNext, ActionPhase::Short) => {
                self.navigate(|progress, view, _| progress.next(view, now))
            }
            (ActionKey::GuidePrev, ActionPhase::Short) => {
                self.navigate(|progress, view, _| progress.prev(view, now))
            }
            (ActionKey::GuideNext, ActionPhase::Long) => {
                let area = self.last_area_for_omni().cloned();
                self.navigate(|progress, view, _| progress.fast_forward(view, area.as_ref()))
            }
            (ActionKey::GuidePrev, ActionPhase::Long) => self.reset_guide_position(),
            _ => return,
        };
        if moved {
            self.confirm_login();
        }
    }

    pub(super) fn reset_guide_position(&mut self) -> bool {
        self.navigate(|progress, view, _| progress.reset(view))
    }

    pub(crate) fn is_start_area(&self, area: &AreaId) -> bool {
        matches!(
            (self.game(), area.as_str()),
            (Game::Poe1, "1_1_1") | (Game::Poe2, "G1_1")
        )
    }

    pub(crate) fn in_start_area(&self) -> bool {
        self.last_observed_area
            .as_ref()
            .is_some_and(|area| self.is_start_area(area))
    }

    /// 시작 지역에 들어간 뒤 슬롯을 고르거나 이름이 나오지 않았다. 가이드가 꺼져 있어도 참이다.
    pub(crate) fn character_unconfirmed(&self) -> bool {
        self.awaiting_slot_selection() && self.selection_level.is_none()
    }

    pub(crate) fn guide_paused(&self) -> bool {
        matches!(
            self.guide_state,
            GuideState::PickerRequested | GuideState::Paused
        )
    }

    pub(crate) fn awaiting_slot_selection(&self) -> bool {
        self.guide_paused() || self.guide_state == GuideState::DisabledPendingSelection
    }

    pub(crate) fn guide_waits_for_area(&self) -> bool {
        self.guide_area.is_none()
    }

    pub(crate) fn restore_guide_area(&mut self, area: &AreaId) -> bool {
        if self.guide_waits_for_area() && !self.log_paused && self.initial_area_allowed {
            self.observe_guide_area(area);
            true
        } else {
            false
        }
    }

    fn observe_guide_area(&mut self, area: &AreaId) -> GuideArea {
        let hides = hides_act_guide(self.game(), area, &self.pack.names);
        self.guide_peek &= hides.is_none();
        let observed = GuideArea {
            hides_guide: hides.unwrap_or_else(|| self.area_hides_guide()),
            in_town: self
                .pack
                .names
                .areas
                .get(area)
                .is_some_and(|area| area.is_town),
            confirmed: true,
        };
        self.guide_area = Some(observed);
        observed
    }

    pub(crate) fn guide_in_town(&self) -> bool {
        self.guide_area
            .map_or_else(|| self.in_town(), |area| area.in_town)
    }

    pub(super) fn area_hides_guide(&self) -> bool {
        self.guide_area.map_or_else(
            || self.active_state().area_hides_guide,
            |area| area.hides_guide,
        )
    }

    /// 이번 실행에서 본 지역이 없으면 숨김 판단이 슬롯을 따르므로, 활성 슬롯의 판단이 바뀔 때
    /// 직접 연 상태를 지운다.
    pub(super) fn drop_unseen_peek(&mut self) {
        self.guide_peek &= self.guide_area.is_some();
    }

    /// 맵이나 전직 시험이라 가이드를 숨겼다. 직접 열었으면 false.
    pub(crate) fn guide_hidden_by_area(&self) -> bool {
        self.area_hides_guide() && !self.guide_peek
    }

    /// 가이드를 직접 연 맵이나 전직 시험에 있다.
    pub(crate) fn guide_peeking(&self) -> bool {
        self.area_hides_guide() && self.guide_peek
    }

    /// 맵이나 전직 시험에서는 그 지역에서만 가이드를 열고 닫는다. 그 밖의 지역이면 false.
    pub(crate) fn toggle_guide_peek(&mut self) -> bool {
        let hides = self.area_hides_guide();
        self.guide_peek ^= hides;
        hides
    }

    pub(crate) fn take_slot_select_request(&mut self) -> bool {
        if self.guide_state != GuideState::PickerRequested {
            return false;
        }
        self.guide_state = GuideState::Paused;
        true
    }

    pub(crate) fn pause_guide(&mut self) {
        self.selection_level = None;
        if !self.guide_enabled() {
            self.guide_state = GuideState::DisabledPendingSelection;
            return;
        }
        self.stop_campaign_timer();
        self.clear_vendor_alert();
        self.guide_state = GuideState::PickerRequested;
    }

    pub(super) fn resume_guide(&mut self) {
        self.guide_state = if self.guide_enabled() {
            GuideState::Running
        } else {
            GuideState::Disabled
        };
        self.selection_level = None;
    }

    pub(crate) fn search_context(&self) -> exile_core::search_strings::EntryContext<'_> {
        let areas = &self.pack.names.areas;
        exile_core::search_strings::EntryContext {
            current_town: self
                .last_area_for_omni()
                .and_then(|id| areas.get(id))
                .filter(|area| area.is_town)
                .map(|area| area.ko.as_str()),
            level: if self.awaiting_slot_selection() {
                self.selection_level
            } else {
                self.active_state().last_level
            },
            previous_area: self
                .last_non_town_area
                .as_ref()
                .and_then(|id| areas.get(id))
                .map(|area| area.ko.as_str()),
        }
    }

    pub(crate) fn clear_vendor_alert(&mut self) {
        self.vendor_notice = VendorNotice::Hidden;
    }

    pub(crate) fn vendor_badge(&self, now: u32) -> Option<VendorBadge> {
        if self.guide_state != GuideState::Running {
            return None;
        }
        let (opacity, update) = match self.vendor_notice {
            VendorNotice::Hidden | VendorNotice::WaitingForTown => return None,
            VendorNotice::TownVisible => (1., VendorBadgeUpdate::Idle),
            VendorNotice::Timed { shown } => match now.wrapping_sub(shown) {
                0..3_000 => (1., VendorBadgeUpdate::WakeAt(shown.wrapping_add(3_000))),
                elapsed @ 3_000..4_000 => (
                    (4_000 - elapsed) as f32 / 1_000.,
                    VendorBadgeUpdate::Animate,
                ),
                _ => return None,
            },
        };
        Some(VendorBadge {
            level: self.active_state().last_level?,
            opacity,
            update,
        })
    }

    pub(crate) fn set_guide_xp_penalty_enabled(&mut self, enabled: bool) -> bool {
        let changed = self.guide_xp_penalty_enabled != enabled;
        self.guide_xp_penalty_enabled = enabled;
        changed
    }

    pub(crate) fn guide_xp_penalty_enabled(&self) -> bool {
        self.guide_xp_penalty_enabled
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

    pub fn apply_log(&mut self, e: &LogEvent, now: u32) {
        debug_assert!(!self.guide_paused() || !self.active_state().character_name.is_empty());
        self.follow_character(e, now);
        match e {
            LogEvent::AreaGenerated { area, level, seed } => {
                self.area_generation += 1;
                self.area_since_login = true;
                self.layout_waits_for_area = false;
                let entering_start = self.is_start_area(area)
                    && (self.last_observed_area.as_ref() != Some(area)
                        || (seed.is_some() && self.last_observed_area_seed != *seed));
                self.last_observed_area_seed = *seed;
                let kind = classify_area(self.game(), area, &self.pack.names, false);
                self.current_area_level = Some(*level);
                self.current_area_safe = matches!(kind, AreaKind::Town | AreaKind::Hideout);
                let guide_area = self.observe_guide_area(area);
                match &mut self.last_observed_area {
                    Some(observed) if observed == area => {}
                    Some(observed) => observed.0.clone_from(&area.0),
                    None => self.last_observed_area = Some(area.clone()),
                }
                if !guide_area.in_town && self.last_non_town_area.as_ref() != Some(area) {
                    self.last_non_town_area = Some(area.clone());
                }
                if entering_start && !self.active_state().character_name.is_empty() {
                    self.pause_guide();
                }
                if self.guide_state != GuideState::Running {
                    return;
                }
                if let Some(login) = &mut self.login
                    && login.areas.last().is_none_or(|(last, _)| last != area)
                {
                    login.areas.push((area.clone(), now));
                }
                self.campaign_enter_area(area);
                if self.vendor_notice == VendorNotice::WaitingForTown {
                    if kind == AreaKind::Town {
                        self.vendor_notice = VendorNotice::TownVisible;
                    }
                } else if !matches!(kind, AreaKind::Town | AreaKind::Hideout) {
                    self.clear_vendor_alert();
                }
                self.follow_area(area, now);
            }
            LogEvent::LoginServerConnected => {
                self.reconnect();
                self.guide_area = None;
                self.guide_peek = false;
            }
            LogEvent::AreaEntered { .. }
            | LogEvent::NpcDialogue { .. }
            | LogEvent::HideoutSpawned
            | LogEvent::InfamousMercenary
            | LogEvent::GraftbloodWarning
            | LogEvent::PlayerDeath { .. } => {}
            LogEvent::PermanentReward {
                character,
                kind,
                delta,
                gained,
            } => {
                if !self.guide_paused()
                    && self.game() == Game::Poe2
                    && character
                        .as_deref()
                        .map_or(!self.character_unconfirmed(), |name| {
                            name == self.active_state().character_name
                        })
                    && let Some(area) = &self.last_observed_area
                    && let Some(bonus) =
                        exile_core::permanent_bonuses::match_reward(area.as_str(), *kind, *delta)
                {
                    if character.is_none()
                        && let Some(login) = &mut self.login
                    {
                        login.unnamed_rewards.push((bonus.id, *gained));
                    }
                    let _ = self.record_permanent_bonus(bonus.id, *gained);
                }
            }
            LogEvent::LevelUp { character, level } => {
                if self.guide_paused() {
                    if self.active_state().character_name == *character {
                        self.selection_level = Some(*level);
                    }
                    return;
                }
                let tracked_elsewhere = self.bank.tracking(character).next().is_some();
                if self.active_state().character_name.is_empty() && !tracked_elsewhere {
                    if self.bank.current().writable {
                        self.confirm_login();
                        let runtime = self.bank.current_mut();
                        runtime.state.character_name.clone_from(character);
                        runtime.state.last_league = None;
                    }
                } else if self.active_state().character_name != *character {
                    if self.other_characters.insert(character.clone()) {
                        self.notices.push(UiNotice::new(
                            "different-character",
                            "다른 캐릭터가 레벨업했습니다",
                            NoticeLevel::Info,
                        ));
                    }
                    if self.in_start_area() && !self.active_state().character_name.is_empty() {
                        self.pause_guide();
                    }
                    return;
                }
                self.selection_level = self.awaiting_slot_selection().then_some(*level);
                let runtime = self.bank.current_mut();
                runtime.state.last_level = Some(*level);
                if runtime.writable {
                    if let Some(league) = &self.log_league {
                        runtime.state.last_league = Some(league.clone());
                    }
                    runtime.dirty = true;
                }
                if let Some(notice) = pob_level_up(runtime, &self.pack, *level) {
                    self.notices.push(notice);
                }
                if self.game() == Game::Poe2 {
                    self.vendor_notice = if !self.guide_enabled()
                        || *level > self.vendor_alert_max_level
                    {
                        VendorNotice::Hidden
                    } else {
                        match self.vendor_alert {
                            exile_core::settings::VendorAlert::Off => VendorNotice::Hidden,
                            exile_core::settings::VendorAlert::Town => VendorNotice::WaitingForTown,
                            exile_core::settings::VendorAlert::LevelUp => {
                                VendorNotice::Timed { shown: now }
                            }
                        }
                    };
                }
            }
            LogEvent::WebRoot { patch } => self.apply_start_patch(Some(patch)),
        }
        debug_assert!(!self.guide_paused() || !self.active_state().character_name.is_empty());
    }

    /// 진행이 바뀌었으면 `true`.
    pub(super) fn navigate(
        &mut self,
        move_progress: impl FnOnce(&mut Progress, &[VisibleStep<'_>], &DataPack) -> ProgressChange,
    ) -> bool {
        let runtime = self.bank.current_mut();
        let view = visible_steps(
            &self.guide,
            &runtime.state.conditions,
            runtime.build.as_ref(),
        );
        if view.is_empty() {
            return false;
        }
        let start = Self::display_range(&view, &runtime.state.progress.display.step).start;
        let mut change = move_progress(&mut runtime.state.progress, &view, &self.pack);
        if !change.display_changed {
            return self.apply_change(change);
        }

        let destination = Self::display_range(&view, &runtime.state.progress.display.step).start;
        let old_act = view[start].act;
        let mut act = view[destination].act;
        let acquired = &mut runtime.state.acquired;
        let claimed_rewards = &mut runtime.state.claimed_rewards;
        let previous_len = acquired.len();
        if runtime.writable
            && destination > start
            && let Some(build) = &runtime.build
        {
            for line in view[start..destination]
                .iter()
                .flat_map(VisibleStep::acquisition_lines)
            {
                if let Some(offer) = build
                    .gems
                    .get(&line.gem)
                    .and_then(|gem| gem.selected.as_ref())
                    .and_then(Candidate::reward_offer)
                    && !acquired.contains(&line.gem)
                {
                    acquired.push(line.gem.clone());
                    claimed_rewards.insert(line.gem.clone(), offer.clone());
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
                let relocation = runtime.state.progress.relocate(&view);
                change.max_changed |= relocation.max_changed;
                change.notice = relocation.notice.or(change.notice);
                act = view[Self::display_range(&view, &runtime.state.progress.display.step).start]
                    .act;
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
        self.apply_change(change)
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

    pub(crate) fn in_hideout(&self) -> bool {
        self.last_area_for_omni()
            .is_some_and(exile_core::datapack::is_hideout)
    }

    pub(crate) fn gem_cut_character(&self) -> (Option<u32>, &[GemId]) {
        if self.character_unconfirmed() {
            return (None, &[]);
        }
        (self.search_context().level, &self.active_state().acquired)
    }

    fn in_library(&self) -> bool {
        self.last_area_for_omni()
            .is_some_and(|area| area.as_str() == "1_3_17_1")
    }

    pub(crate) fn purchase_act(&self) -> u8 {
        if self.in_library() && self.area_for_layout().is_some() {
            3
        } else {
            self.displayed_act()
        }
    }

    /// 지금 지역의 상인에게 살 젬. 은신처의 릴리는 모든 젬을 팔아 빌드 전체를 센다.
    pub(crate) fn purchase_targets(&self) -> Vec<GemId> {
        if !self.guide_enabled()
            || self.guide_paused()
            || (self.in_library() && self.area_for_layout().is_none())
        {
            return Vec::new();
        }
        self.active_plan().map_or_else(Vec::new, |plan| {
            if self.in_hideout() {
                plan.lilly_targets(self.pack())
            } else {
                plan.vendor_targets_at(self.purchase_act(), self.in_library())
            }
        })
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
        let position = &self.bank.current().state.progress.display;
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
        let range = Self::display_range(&view, &runtime.state.progress.display.step);
        let steps = &view[range.clone()];
        let first = steps.first();
        let act = first.map_or(runtime.state.progress.display.act, |visible| visible.act);
        let starts: Vec<_> = page_starts(&view)
            .into_iter()
            .filter(|&start| view[start].act == act)
            .collect();
        let page_index = starts
            .iter()
            .position(|&start| start == range.start)
            .unwrap_or(0);
        let guide_label = runtime.pob.as_ref().and_then(|pob| {
            let profession = self.profession(pob)?;
            let label = if self.guide_missing() && profession.ends_with('막') {
                profession
                    .strip_suffix(&format!(" | {}막", runtime.state.progress.display.act))
                    .unwrap_or(profession)
            } else {
                profession
            };
            let label = label.trim();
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
        let mut shown_rewards = HashSet::new();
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
                .filter(|l| l.source == Source::Quest && shown_rewards.insert(&l.gem))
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
                    text: if n == 0 {
                        format!(" {} ", crate::ui::theme::glyph::ARROW)
                    } else {
                        ", ".to_owned()
                    },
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
                let mut text = vec![
                    Span {
                        kind: SpanKind::Icon(Icon::Buy),
                        text: String::new(),
                    },
                    Span {
                        kind: SpanKind::Buy,
                        text: "젬 구매".into(),
                    },
                ];
                for part in hotkey::hold_hint(&self.omni_label, "길게", hotkey::HoldKind::Long) {
                    let (kind, label) = match part {
                        hotkey::HintPart::Keys(key) | hotkey::HintPart::Hold { key, .. } => {
                            (SpanKind::Key, key)
                        }
                        hotkey::HintPart::Text(text) => (SpanKind::Muted, text.trim()),
                    };
                    if !label.is_empty() {
                        text.push(Span {
                            kind,
                            text: label.into(),
                        });
                    }
                }
                lines.push(DisplayedLine {
                    text,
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
                        Piece::Text(_) | Piece::Icon(_) | Piece::QuestItem(_) | Piece::Hint(_) => {
                            None
                        }
                    })
            })
            .map(AreaId::from);
        let step = DisplayedStep {
            act,
            page_index,
            page_count: starts.len(),
            guide_label,
            step_id: first
                .map_or(&runtime.state.progress.display.step, |visible| {
                    &visible.step.id
                })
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
            self.bank.current().state.progress.max.step.0.clone(),
            self.bank.current().state.progress.display.step.0.clone(),
        )
    }

    pub fn apply_log_status(&mut self, status: LogStatus) -> bool {
        if self.log_status == status {
            return false;
        }
        self.log_status = status;
        match self.log_status {
            LogStatus::Healthy => log::info!("게임 로그를 다시 읽습니다"),
            LogStatus::Unreadable { .. } | LogStatus::Stale { .. } => {
                self.layout_waits_for_area = true;
                if let Some(area) = &mut self.guide_area {
                    area.confirmed = false;
                }
                log::warn!("[paths] log_file 상태: {}", self.log_status_label());
            }
        }
        true
    }

    pub(crate) fn attach_log(&mut self) {
        let wait = self.layout_waits_for_area || self.area_generation != 0;
        self.reset_log_status();
        self.layout_waits_for_area = wait;
    }

    pub(crate) fn reset_log_status(&mut self) {
        self.reconnect();
        self.log_status = LogStatus::Healthy;
        self.last_observed_area = None;
        self.guide_area = None;
        self.initial_area_allowed = !self.log_paused;
        self.guide_peek = false;
        self.last_observed_area_seed = None;
        self.take_slot_select_request();
        self.last_non_town_area = None;
        self.current_area_level = None;
        self.current_area_safe = false;
        self.clear_vendor_alert();
    }

    pub(crate) fn log_status(&self) -> &LogStatus {
        &self.log_status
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
                "게임 로그를 읽지 못합니다. 설정 > 고급 설정 > 로그 파일을 확인하세요"
            }
            LogStatus::Stale { .. } => {
                "게임 로그가 갱신되지 않습니다. 설정 > 고급 설정 > 로그 파일을 확인하세요"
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
        self.bank.current().state.progress.last_area.as_ref()
    }

    pub(crate) fn last_area_for_omni(&self) -> Option<&AreaId> {
        self.last_observed_area
            .as_ref()
            .or_else(|| self.last_area())
    }

    /// 배치도와 도서관 구매는 첫 지역이나 로그 공백 전까지만 저장된 지역을 쓴다.
    pub(crate) fn area_for_layout(&self) -> Option<&AreaId> {
        self.last_area_for_omni()
            .filter(|_| !self.log_paused && !self.layout_waits_for_area)
    }

    pub(crate) fn entered_area(&self) -> Option<&AreaId> {
        self.last_observed_area
            .as_ref()
            .filter(|_| !self.log_paused && !self.layout_waits_for_area)
    }

    pub(crate) fn town_confirmed(&self) -> bool {
        !self.log_paused
            && self
                .guide_area
                .is_some_and(|area| area.confirmed && area.in_town)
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

    pub(super) fn apply_change(&mut self, change: ProgressChange) -> bool {
        let moved = change.max_changed || change.display_changed;
        let runtime = self.bank.current_mut();
        runtime.dirty |= runtime.writable && moved;
        runtime.follow_saved_area &= !moved;
        let (key, text) = match change.notice {
            None => return moved,
            Some(ProgressNotice::StartReached) => ("start-reached", "가이드의 처음입니다".into()),
            Some(ProgressNotice::EndReached) => ("end-reached", "가이드의 마지막입니다".into()),
            Some(ProgressNotice::NoTarget) => {
                ("no-target", "현재 지역의 다음 단계가 없습니다".into())
            }
            Some(ProgressNotice::Relocated) => (
                "relocated",
                format!(
                    "가이드가 바뀌어 {}막 처음으로 옮겼습니다",
                    self.bank.current().state.progress.display.act
                ),
            ),
        };
        self.notices
            .push(UiNotice::new(key, text, NoticeLevel::Info));
        moved
    }
}
