use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    sync::Arc,
    time::{Duration, Instant},
};

use exile_core::{
    acquire::{AvailabilityCounts, BuildPlan},
    datapack::DataPack,
    game::Game,
    guide::{Conditions, Guide, visible_steps},
    ids::AreaId,
    pob::{Pob, PobError},
    progress::Progress,
    settings::Settings,
    state::{PobRaw, SlotState, initial_skill_selection, initial_tree_selection},
    timer::{CampaignClock, CampaignCsv},
};
use exile_platform::log_reader::LogStatus;

use crate::copy::{action, feature, notice};
use crate::slots::{
    ImportTarget, ImportToken, ImportedPob, RuntimeSlot, SlotBank, SlotRemoval, SlotSnapshot,
    read_only,
};

pub const GUIDE_NAME_MAX_CHARS: usize = 40;
/// Build select title for a slot with no guide name, PoB or character.
const UNNAMED_BUILD: &str = "이름 없음";

mod campaign;
mod edits;
mod guide;
mod pob_level;

#[cfg(test)]
mod tests;

pub(crate) use guide::VendorBadgeUpdate;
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
    GuideCopy(CopyNoticeAction),
    RestartDatapack,
    DismissDatapack,
    OpenGuideSelect,
    DismissMissingPob,
    /// Resets the active slot's progress for the waiting character offered as `token`.
    StartNewRun {
        token: u64,
    },
    /// Opens the build list for the waiting character offered as `token`.
    SwitchBuild {
        token: u64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopyNoticeAction {
    ResetCopy { act: u8 },
    KeepCopy { act: u8 },
}

impl CopyNoticeAction {
    pub(crate) fn act(self) -> u8 {
        let (Self::ResetCopy { act } | Self::KeepCopy { act }) = self;
        act
    }

    fn label(self) -> &'static str {
        match self {
            Self::ResetCopy { .. } => "기본으로",
            Self::KeepCopy { .. } => "유지",
        }
    }
}

impl NoticeAction {
    pub(crate) fn copy(self) -> Option<CopyNoticeAction> {
        match self {
            Self::GuideCopy(action) => Some(action),
            Self::RestartDatapack
            | Self::DismissDatapack
            | Self::OpenGuideSelect
            | Self::DismissMissingPob
            | Self::StartNewRun { .. }
            | Self::SwitchBuild { .. } => None,
        }
    }

    /// The label a two-step action shows once armed. The first click only arms it.
    pub fn confirm_label(self) -> Option<&'static str> {
        match self {
            Self::StartNewRun { .. } => Some("정말 새로 시작"),
            Self::GuideCopy(_)
            | Self::RestartDatapack
            | Self::DismissDatapack
            | Self::OpenGuideSelect
            | Self::DismissMissingPob
            | Self::SwitchBuild { .. } => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::GuideCopy(action) => action.label(),
            Self::RestartDatapack => action::RESTART_NOW,
            Self::DismissDatapack => "나중에",
            Self::OpenGuideSelect => feature::GUIDE_SELECT,
            Self::DismissMissingPob => action::CLOSE,
            Self::StartNewRun { .. } => "이 빌드로 새로 시작",
            Self::SwitchBuild { .. } => "다른 빌드 선택",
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
    pub detail: Option<String>,
    pub level: NoticeLevel,
    pub actions: Vec<NoticeAction>,
}

const GEM_POB_PROMPT_KEY: &str = "gem-pob-required";
pub const NEW_CHARACTER_KEY: &str = "new-character";

impl UiNotice {
    pub fn new(key: impl Into<String>, text: impl Into<String>, level: NoticeLevel) -> Self {
        Self {
            key: key.into(),
            text: text.into(),
            detail: None,
            level,
            actions: Vec::new(),
        }
    }

    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        let detail = detail.into();
        self.detail = (!detail.trim().is_empty()).then_some(detail);
        self
    }

    pub(crate) fn missing_gem_pob(guide_enabled: bool) -> Self {
        let mut notice = Self::new(GEM_POB_PROMPT_KEY, notice::NO_POB, NoticeLevel::Info);
        if guide_enabled {
            notice.actions = vec![
                NoticeAction::OpenGuideSelect,
                NoticeAction::DismissMissingPob,
            ];
        }
        notice
    }

    /// Asks what to do when a new character starts on a slot that already had one. A
    /// read-only slot can't restart, so it only offers another build.
    pub(crate) fn new_character(
        token: u64,
        character: &str,
        level: u32,
        build: &str,
        can_restart: bool,
    ) -> Self {
        let mut notice = Self::new(
            NEW_CHARACTER_KEY,
            format!("현재 캐릭터: {character} (Lv.{level})"),
            NoticeLevel::Info,
        )
        .with_detail(format!("사용 중인 빌드: {build}"));
        notice.actions = can_restart
            .then_some(NoticeAction::StartNewRun { token })
            .into_iter()
            .chain([NoticeAction::SwitchBuild { token }])
            .collect();
        notice
    }

    pub(crate) fn is_gem_pob_prompt(&self) -> bool {
        self.key == GEM_POB_PROMPT_KEY && self.actions.contains(&NoticeAction::OpenGuideSelect)
    }

    pub(crate) fn empty_acquisition_view() -> Self {
        Self::new(
            "acquire-update",
            notice::NO_VISIBLE_STEP,
            NoticeLevel::Error,
        )
    }
}

/// Labels are for display in the slot window only, never for notices or logs.
pub struct SlotSummary {
    pub delete_action: Option<SlotDeleteAction>,
    pub number: u8,
    pub label: String,
    pub occupied: bool,
    pub writable: bool,
    pub guide_max_act: Option<u8>,
    /// Build select title: the guide name, else main skill and ascendancy, else the character.
    pub title: String,
    /// The character name read from the log; `None` until a character levels on this slot.
    pub character: Option<String>,
    pub level: Option<u32>,
    pub has_pob: bool,
    pub league: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlotDeleteAction {
    Delete,
    Clear,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SlotSaveFollowUp {
    None,
    ReportFailure,
    FlushPending,
}

pub struct Session {
    pack: Arc<DataPack>,
    pub(crate) anoints: (
        Arc<exile_core::anoints::AnointDatabase>,
        exile_core::anoints::LoadStatus,
    ),
    guide: Guide,
    guide_enabled: bool,
    display_cache: RefCell<Option<guide::CachedDisplay>>,
    template_cache: RefCell<guide::ParsedTemplates>,
    bank: SlotBank,
    view_generation: u64,
    guide_page_generation: u64,
    area_generation: u64,
    lookahead: usize,
    omni_label: String,
    guide_key_labels: (String, String),
    patch: PatchState,
    /// League version from the game's start line, stamped on the slot whose character levels.
    log_league: Option<String>,
    log_status: LogStatus,
    notices: Vec<UiNotice>,
    pob_copy_notice: Option<UiNotice>,
    last_observed_area: Option<AreaId>,
    last_non_town_area: Option<AreaId>,
    vendor_alert: exile_core::settings::VendorAlert,
    vendor_alert_max_level: u32,
    vendor_level: Option<u32>,
    guide_xp_penalty_enabled: bool,
    current_area_level: Option<u32>,
    awaiting_start_level: bool,
    current_area_safe: bool,
    vendor_pending: bool,
    vendor_visible_at: Option<u32>,
    campaign_timer_enabled: bool,
    campaign_clock: CampaignClock,
    campaign_log_paused: bool,
    campaign_since_save: Duration,
    campaign_runs: Vec<CampaignCsv>,
    campaign_best: Option<Vec<u64>>,
    other_characters: std::collections::HashSet<String>,
    /// A new character that started on a slot bound to another one. It stays unbound
    /// until the player restarts a build for it or picks a slot it can take.
    pending_character: Option<PendingCharacter>,
    pending_tokens: u64,
    change_character_on_level: bool,
    poe2_log_identity: Poe2LogIdentity,
}

#[derive(Default)]
struct Poe2LogIdentity {
    known: HashMap<String, Poe2SlotBinding>,
    observed: Option<String>,
}

enum Poe2SlotBinding {
    Unlinked,
    BoundTo { slot: u8, epoch: u64 },
}

struct PendingCharacter {
    token: u64,
    slot: u8,
    name: String,
    level: u32,
}

fn import_summary(
    counts: Option<AvailabilityCounts>,
    unresolved: &[String],
    tree_bad: usize,
    tree_legacy: usize,
) -> UiNotice {
    let mut text = String::from("PoB를 불러왔습니다");
    if let Some(AvailabilityCounts { yes, no, unknown }) = counts {
        let total = yes + no + unknown;
        text.push_str(&format!(" | 젬 {total}개"));
        if total > 0 {
            text.push_str(&format!("(획득 {yes}, 획득 불가 {no}, 미상 {unknown})"));
        }
    }
    if !unresolved.is_empty() {
        let shown = unresolved.len().min(3);
        let names: Vec<_> = unresolved[..shown]
            .iter()
            .map(|name| match name.char_indices().nth(32) {
                Some((end, _)) => format!("{}…", &name[..end]),
                None => name.clone(),
            })
            .collect();
        text.push_str(&format!(
            " | 인식 못한 젬 {}개: {}",
            unresolved.len(),
            names.join(", ")
        ));
        if unresolved.len() > shown {
            text.push_str(&format!(" 외 {}개", unresolved.len() - shown));
        }
    }
    if tree_bad > 0 {
        text.push_str(&format!(
            " | 트리 {tree_bad}개는 이 데이터 팩에서 지원하지 않습니다"
        ));
    }
    if tree_legacy > 0 {
        text.push_str(" | 트리를 지난 리그 버전으로 표시합니다");
    }
    let level = if !unresolved.is_empty() || tree_bad > 0 {
        NoticeLevel::Error
    } else {
        NoticeLevel::Info
    };
    UiNotice::new("pob-import-summary", text, level)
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
            if settings.guide.enabled
                && !(game == Game::Poe2 && guide.files.is_empty())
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
                    notice::NO_VISIBLE_STEP,
                    NoticeLevel::Error,
                ));
            }
        }
        let notices = std::mem::take(&mut bank.notices);
        let mut session = Session {
            anoints: {
                let (db, status) =
                    exile_core::anoints::AnointDatabase::load(pack.meta.game, &pack.dir);
                (Arc::new(db), status)
            },
            pack,
            guide,
            guide_enabled: settings.guide.enabled,
            display_cache: RefCell::default(),
            template_cache: RefCell::default(),
            bank,
            view_generation: 1,
            guide_page_generation: 0,
            area_generation: 0,
            lookahead: settings.progress.lookahead_steps as usize,
            omni_label: settings.hotkeys.omni.label(),
            guide_key_labels: (
                settings.hotkeys.guide_prev.label(),
                settings.hotkeys.guide_next.label(),
            ),
            patch: PatchState::Unknown,
            log_league: None,
            log_status: LogStatus::Healthy,
            notices,
            pob_copy_notice: None,
            last_observed_area: None,
            last_non_town_area: None,
            vendor_alert: settings.vendor_alert,
            vendor_alert_max_level: settings.vendor_alert_max_level,
            vendor_level: None,
            guide_xp_penalty_enabled: settings.guide.enabled && settings.guide.guide_xp_penalty,
            current_area_level: None,
            awaiting_start_level: false,
            current_area_safe: false,
            vendor_pending: false,
            vendor_visible_at: None,
            campaign_timer_enabled: settings.guide.enabled && settings.guide.campaign_timer,
            campaign_clock: CampaignClock::default(),
            campaign_log_paused: false,
            campaign_since_save: Duration::ZERO,
            campaign_runs: Vec::new(),
            campaign_best: None,
            other_characters: Default::default(),
            pending_character: None,
            pending_tokens: 0,
            change_character_on_level: false,
            poe2_log_identity: Poe2LogIdentity::default(),
        };
        session.refresh_guide_page_warning();
        Ok(session)
    }

    pub fn game(&self) -> Game {
        self.pack.meta.game
    }

    pub(crate) fn guide_enabled(&self) -> bool {
        self.guide_enabled
    }

    pub(crate) fn gem_pob_help_available(&self) -> bool {
        self.guide_enabled() && self.active_pob().is_none()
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

    pub fn guide_key_labels(&self) -> (String, String) {
        self.guide_key_labels.clone()
    }

    pub fn slot_summaries(&self) -> Vec<SlotSummary> {
        self.summaries(false)
    }

    pub fn guide_slot_summaries(&self) -> Vec<SlotSummary> {
        self.summaries(true)
    }

    fn is_blank_slot(&self, entry: &RuntimeSlot) -> bool {
        if !entry.state.is_default_content() || entry.progress.last_area.is_some() {
            return false;
        }
        let default_view = visible_steps(&self.guide, &Conditions::default(), None);
        let start = Progress::start(&default_view);
        entry.progress.max == start.max && entry.progress.display == start.display
    }

    pub(crate) fn slot_delete_action(&self, slot: u8) -> Option<SlotDeleteAction> {
        let entry = self
            .bank
            .entries
            .get(&slot)
            .filter(|entry| entry.writable)?;
        if self.bank.entries.len() > 1 {
            Some(SlotDeleteAction::Delete)
        } else if self.is_blank_slot(entry) {
            None
        } else {
            Some(SlotDeleteAction::Clear)
        }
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
                            let profession =
                                entry.pob.as_ref().and_then(|pob| self.profession(pob));
                            if guide {
                                let profession = profession.unwrap_or("—");
                                if guide_missing {
                                    profession.to_owned()
                                } else {
                                    format!("{profession} | {}막", entry.progress.display.act)
                                }
                            } else {
                                let state = &entry.state;
                                let name = [&state.guide_name, &state.character_name]
                                    .into_iter()
                                    .find(|name| !name.is_empty())
                                    .map_or("새 가이드", String::as_str);
                                profession.map_or_else(
                                    || name.to_owned(),
                                    |job| format!("{name} / {job}"),
                                )
                            }
                        },
                    ),
                    delete_action: self.slot_delete_action(number),
                    occupied: entry.is_some(),
                    writable: entry.is_some_and(|entry| entry.writable),
                    guide_max_act: entry
                        .map(|entry| entry.progress.max.act)
                        .filter(|&act| !guide_missing && act > 0),
                    title: entry.map_or_else(String::new, |entry| self.build_title(entry)),
                    character: entry
                        .map(|entry| entry.state.character_name.clone())
                        .filter(|name| !name.is_empty()),
                    level: entry.and_then(|entry| entry.state.last_level),
                    has_pob: entry.is_some_and(|entry| entry.pob.is_some()),
                    league: entry.and_then(|entry| entry.state.last_league.clone()),
                }
            })
            .collect()
    }

    /// Korean ascendancy name, else the class name.
    fn profession(&self, pob: &Pob) -> Option<&str> {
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
    }

    /// The current slot's build and act, for the new character notice. A slot with no
    /// guide name and no PoB goes by the character bound to it.
    fn run_line(&self) -> String {
        let entry = self.bank.current();
        let state = &entry.state;
        let mut parts = Vec::new();
        if !state.guide_name.is_empty() {
            parts.push(state.guide_name.clone());
        } else if let Some(pob) = &entry.pob {
            parts.extend(
                pob.main_skill(&self.pack)
                    .and_then(|gem| self.pack.names.gems.get(gem))
                    .map(|name| name.ko.clone()),
            );
            parts.extend(self.profession(pob).map(str::to_owned));
        } else if !state.character_name.is_empty() {
            parts.push(state.character_name.clone());
        }
        if parts.is_empty() {
            parts.push(UNNAMED_BUILD.into());
        }
        if !self.guide_missing() {
            parts.push(format!("{}막", entry.progress.display.act));
        }
        parts.join("  ")
    }

    fn build_title(&self, entry: &RuntimeSlot) -> String {
        let state = &entry.state;
        if !state.guide_name.is_empty() {
            return state.guide_name.clone();
        }
        let Some(pob) = &entry.pob else {
            return if state.character_name.is_empty() {
                UNNAMED_BUILD.into()
            } else {
                state.character_name.clone()
            };
        };
        let names = &self.pack.names;
        let skill = pob
            .main_skill(&self.pack)
            .and_then(|gem| names.gems.get(gem))
            .map(|name| name.ko.as_str());
        match (skill, self.profession(pob)) {
            (Some(skill), Some(profession)) => format!("{skill} {profession}"),
            (Some(name), None) | (None, Some(name)) => name.to_owned(),
            (None, None) => UNNAMED_BUILD.into(),
        }
    }

    pub fn active_state(&self) -> &SlotState {
        &self.bank.current().state
    }

    pub fn active_pob(&self) -> Option<&Pob> {
        self.bank.current().pob.as_ref()
    }

    pub fn raw_pob(&self, slot: u8) -> Option<&str> {
        self.bank
            .entries
            .get(&slot)?
            .state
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
                notice::NO_GUIDE,
                NoticeLevel::Error,
            ));
        }
        if self.bank.active != slot {
            self.stop_campaign_timer();
            self.bank.active = slot;
            self.change_character_on_level = false;
            self.vendor_level = None;
            self.current_area_level = None;
            self.awaiting_start_level = false;
            self.current_area_safe = false;
            self.clear_vendor_alert();
            self.refresh_guide_page_warning();
            self.advance_view();
            self.place_pending_character();
            if let Some(detail) = self.guide_location_detail() {
                self.notices.push(
                    UiNotice::new(
                        "guide-slot-selected",
                        format!("{slot}번 가이드를 선택했습니다"),
                        NoticeLevel::Info,
                    )
                    .with_detail(detail),
                );
            }
        }
        Ok(())
    }

    /// Adds an empty guide and selects it.
    pub fn add_slot(&mut self) -> Result<u8, UiNotice> {
        let slot = self
            .bank
            .create(&self.pack, &self.guide, self.guide_enabled)?;
        self.select_slot(slot)?;
        Ok(slot)
    }

    /// Copies `source`'s build into a free slot with a fresh run. Only copying the active
    /// guide switches to the copy.
    pub fn duplicate_slot(&mut self, source: u8) -> Result<u8, UiNotice> {
        let slot = self
            .bank
            .duplicate(source, &self.pack, &self.guide, self.guide_enabled)?;
        if source == self.bank.active {
            self.select_slot(slot)?;
        }
        Ok(slot)
    }

    /// Names a guide. An empty name falls back to the character name.
    pub fn rename_slot(&mut self, slot: u8, name: &str) -> Result<(), UiNotice> {
        let runtime = self.bank.slot_mut(slot)?;
        if !runtime.writable {
            return Err(read_only());
        }
        let name: String = name
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(GUIDE_NAME_MAX_CHARS)
            .collect();
        if runtime.state.guide_name != name {
            runtime.state.guide_name = name;
            runtime.dirty = true;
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
            .map(|summary| summary.is_some())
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
    ) -> Result<Option<UiNotice>, UiNotice> {
        if !self.bank.matches(token) {
            return Ok(None);
        }
        self.bank.cancel_import(token);
        let imported = result
            .map_err(|error| UiNotice::new("pob-import", error.to_string(), NoticeLevel::Error))?;
        let mut seen = HashSet::new();
        let unresolved: Vec<_> = imported
            .pob
            .warnings
            .iter()
            .map(|warning| {
                let name = warning
                    .name_spec
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ");
                if name.is_empty() {
                    "(이름 없음)".to_owned()
                } else {
                    name
                }
            })
            .filter(|name| seen.insert(name.clone()))
            .collect();
        let (mut tree_bad, mut tree_legacy) = (0, 0);
        if self.game() == Game::Poe1 {
            for spec in &imported.pob.specs {
                match exile_core::tree::version::resolve(&spec.tree_version, &self.pack) {
                    Ok(tree) => tree_legacy += usize::from(tree.legacy.is_some()),
                    Err(_) => tree_bad += 1,
                }
            }
        }
        let previous = self.bank.entries.get(&token.slot);
        let mut state = previous.map_or_else(SlotState::default, |previous| SlotState {
            progress: previous.progress_snapshot(),
            ..previous.state.clone()
        });
        if self.game() == Game::Poe1 {
            state.conditions.bandit = imported.pob.bandit;
        }
        state.skill_set_selection = initial_skill_selection(&imported.pob);
        state.tree_selection = initial_tree_selection(&imported.pob);
        if let Some(stage) = state
            .last_level
            .and_then(|level| imported.pob.tree_for_level(level, &state.tree_selection))
            .and_then(|index| u32::try_from(index).ok())
        {
            state.tree_stage = stage;
        }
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
            self.guide_enabled,
            &mut notices,
        );
        let mut runtime =
            runtime.map_err(|text| UiNotice::new("pob-import", text, NoticeLevel::Error))?;
        let mut summary = import_summary(
            runtime.build.as_ref().map(BuildPlan::availability_counts),
            &unresolved,
            tree_bad,
            tree_legacy,
        );
        runtime.dirty = true;
        runtime.save_retry = self
            .bank
            .entries
            .get(&token.slot)
            .and_then(|slot| slot.save_retry);
        self.bank.entries.insert(token.slot, runtime);
        self.notices.extend(notices);
        if self.bank.active == token.slot {
            self.change_character_on_level = false;
            self.refresh_guide_page_warning();
            self.advance_view();
            // The slot now holds another build, so an earlier restart offer must not reset it.
            if let Some(pending) = self.pending_character.take() {
                self.offer_new_run(pending.name, pending.level);
            }
            if let Some(detail) = self.guide_location_detail() {
                summary = summary.with_detail(detail);
            }
        }
        Ok(Some(summary))
    }

    pub fn delete_slot(&mut self, slot: u8) -> Result<(), UiNotice> {
        let deleting_active = slot == self.bank.active;
        let clearing_last = self.bank.entries.len() == 1;
        self.bank
            .delete(slot, &self.pack, &self.guide, self.guide_enabled)?;
        if deleting_active {
            self.change_character_on_level = false;
            self.vendor_level = None;
            self.current_area_level = None;
            self.awaiting_start_level = false;
            self.current_area_safe = false;
            self.clear_vendor_alert();
            self.campaign_clock.stop();
            self.campaign_since_save = Duration::ZERO;
            self.refresh_guide_page_warning();
            if clearing_last {
                self.pending_character = None;
            } else {
                self.place_pending_character();
            }
        }
        self.advance_view();
        Ok(())
    }

    /// The offer the new character notice answers, while a character waits for a slot.
    pub(crate) fn pending_new_run_token(&self) -> Option<u64> {
        self.pending_character.as_ref().map(|pending| pending.token)
    }

    /// Offers the active slot to a new character found on a slot bound to another one.
    fn offer_new_run(&mut self, name: String, level: u32) {
        self.stop_campaign_timer();
        self.pending_tokens += 1;
        self.pending_character = Some(PendingCharacter {
            token: self.pending_tokens,
            slot: self.bank.active,
            name,
            level,
        });
        self.notices.extend(self.pending_new_run_notice());
    }

    /// The new character notice for the waiting character, shown again when the player
    /// opens the build list so closing it without a pick keeps the offer.
    pub(crate) fn pending_new_run_notice(&self) -> Option<UiNotice> {
        let pending = self.pending_character.as_ref()?;
        Some(UiNotice::new_character(
            pending.token,
            &pending.name,
            pending.level,
            &self.run_line(),
            self.bank.current().writable,
        ))
    }

    /// After a slot change, binds the waiting character to the new active slot when that
    /// slot is free or already theirs, and otherwise offers that slot instead.
    fn place_pending_character(&mut self) {
        let Some(pending) = self.pending_character.take() else {
            return;
        };
        let bound = &self.active_state().character_name;
        if bound.is_empty() || *bound == pending.name {
            self.bind_character(&pending.name, pending.level);
        } else {
            self.offer_new_run(pending.name, pending.level);
        }
    }

    fn bind_character(&mut self, name: &str, level: u32) {
        if self.game() == Game::Poe2 {
            self.record_poe2_slot_binding(name, true);
            self.poe2_log_identity.observed = Some(name.to_owned());
        }
        let league = self.log_league.clone();
        let runtime = self.bank.current_mut();
        runtime.state.character_name = name.to_owned();
        runtime.state.last_level = Some(level);
        runtime.state.last_league = league;
        runtime.dirty = true;
    }

    fn record_poe2_slot_binding(&mut self, name: &str, explicit: bool) {
        let Some(identity) = self.poe2_log_identity.known.get_mut(name) else {
            return;
        };
        if !explicit
            && let Poe2SlotBinding::BoundTo { slot, epoch } = identity
            && self.bank.epoch(*slot) == Some(*epoch)
            && self
                .bank
                .entries
                .get(slot)
                .is_some_and(|runtime| runtime.state.character_name == name)
        {
            return;
        }
        let slot = self.bank.active;
        let epoch = self.bank.epoch(slot).expect("active slot exists");
        *identity = Poe2SlotBinding::BoundTo { slot, epoch };
    }

    pub fn build_plan(&self) -> Option<&BuildPlan> {
        self.bank.current().build.as_ref()
    }

    pub fn take_notices(&mut self) -> Vec<UiNotice> {
        std::mem::take(&mut self.notices)
    }

    pub fn take_slot_saves(&mut self) -> Vec<SlotSnapshot> {
        self.bank.snapshots(false, Instant::now())
    }

    pub(crate) fn slot_retry_due(&self, now: Instant) -> bool {
        self.bank.entries.values().any(|slot| {
            slot.writable && slot.dirty && slot.save_retry.is_some_and(|retry| retry.is_due(now))
        })
    }

    pub(crate) fn finish_slot_save(
        &mut self,
        slot: u8,
        saved: &Result<(), String>,
        now: Instant,
    ) -> SlotSaveFollowUp {
        let Some(runtime) = self.bank.entries.get_mut(&slot) else {
            return match saved {
                Ok(()) => SlotSaveFollowUp::None,
                Err(_) => SlotSaveFollowUp::ReportFailure,
            };
        };
        match saved {
            Ok(()) => {
                if runtime.save_retry.take().is_some() && runtime.dirty {
                    SlotSaveFollowUp::FlushPending
                } else {
                    SlotSaveFollowUp::None
                }
            }
            Err(_) => {
                runtime.dirty = true;
                let retry = crate::slots::SaveRetry::WaitingUntil(now + Duration::from_secs(3));
                if runtime.save_retry.replace(retry).is_none() {
                    SlotSaveFollowUp::ReportFailure
                } else {
                    SlotSaveFollowUp::None
                }
            }
        }
    }

    pub fn final_slot_saves(&mut self) -> Vec<SlotSnapshot> {
        self.cancel_imports();
        self.bank.snapshots(true, Instant::now())
    }

    /// Drain before snapshots so a recreated number's write follows its delete.
    pub fn take_slot_removals(&mut self) -> Vec<SlotRemoval> {
        self.bank.take_removals()
    }
}
