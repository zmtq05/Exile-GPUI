use std::{
    cell::RefCell,
    collections::HashSet,
    sync::Arc,
    time::{Duration, Instant},
};

use exile_core::{
    acquire::{AvailabilityCounts, BuildPlan},
    datapack::DataPack,
    game::Game,
    guide::{Conditions, Guide, visible_steps},
    ids::AreaId,
    pob::{Pob, PobError, notes::PobNotes},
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
mod follow;
mod guide;
mod pob_level;

#[cfg(test)]
mod follow_tests;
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
    RestartToUpdate,
    DismissUpdate,
    OpenReleases,
    OpenSlotSelect,
    OpenAdvancedSettings,
    OpenRegexSettings,
    DismissMissingPob,
    /// 시작할 때 오류가 난 가이드 사본을 백업하고 기본 가이드로 되돌린다.
    ResetBrokenGuide,
    DismissGuideError,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopyNoticeAction {
    ResetCopy { act: u8, user_hash: [u8; 32] },
    KeepCopy { act: u8 },
}

impl CopyNoticeAction {
    pub(crate) fn act(self) -> u8 {
        let (Self::ResetCopy { act, .. } | Self::KeepCopy { act }) = self;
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
            Self::RestartToUpdate
            | Self::DismissUpdate
            | Self::OpenReleases
            | Self::OpenSlotSelect
            | Self::OpenAdvancedSettings
            | Self::OpenRegexSettings
            | Self::DismissMissingPob
            | Self::ResetBrokenGuide
            | Self::DismissGuideError => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::GuideCopy(action) => action.label(),
            Self::RestartToUpdate => action::RESTART_NOW,
            Self::DismissUpdate => "나중에",
            Self::OpenReleases => action::RELEASES,
            Self::OpenSlotSelect => feature::SLOT_SELECT,
            Self::OpenAdvancedSettings => action::OPEN_ADVANCED_SETTINGS,
            Self::OpenRegexSettings => action::ADD_IN_SETTINGS,
            Self::DismissMissingPob | Self::DismissGuideError => action::CLOSE,
            Self::ResetBrokenGuide => action::RESET_GUIDE,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeLevel {
    Success,
    Info,
    Warning,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiNotice {
    pub key: String,
    pub text: String,
    pub detail: Option<String>,
    /// 상세 문장 앞에서 키캡으로 표시할 단축키의 바이트 수. 0이면 전체를 글자로 그린다.
    pub detail_key_len: usize,
    pub level: NoticeLevel,
    pub actions: Vec<NoticeAction>,
    /// 커서 옆이 아니라 게임 화면 위쪽 가운데에 띄운다. 누를 버튼이 없는 알림에만 쓴다.
    pub top_center: bool,
    /// 글자를 크게 쓴다. 게임 중에 놓치기 쉬운 알림에 쓴다.
    pub large: bool,
    /// 떠 있는 시간(초). 없으면 종류와 내용으로 정한다.
    pub hold_secs: Option<u32>,
}

const GEM_POB_PROMPT_KEY: &str = "gem-pob-required";

impl UiNotice {
    /// 답을 기다리지 않고 스스로 사라지는 알림. 바로 가기 버튼만 있는 알림도 여기에 든다.
    pub(crate) fn is_transient(&self) -> bool {
        matches!(
            self.actions.as_slice(),
            [] | [NoticeAction::OpenRegexSettings]
        )
    }

    pub(crate) fn failure(
        key: impl Into<String>,
        message: &'static str,
        error: impl crate::startup_messages::LogDetail,
    ) -> Self {
        Self::new(
            key,
            crate::startup_messages::report_error(message, error),
            NoticeLevel::Error,
        )
    }

    pub fn new(key: impl Into<String>, text: impl Into<String>, level: NoticeLevel) -> Self {
        Self {
            key: key.into(),
            text: text.into(),
            detail: None,
            detail_key_len: 0,
            level,
            actions: Vec::new(),
            top_center: false,
            large: false,
            hold_secs: None,
        }
    }

    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        let detail = detail.into();
        self.detail = (!detail.trim().is_empty()).then_some(detail);
        self.detail_key_len = 0;
        self
    }

    pub fn with_detail_key(mut self, key: &str) -> Self {
        self.detail_key_len = match self.detail.as_deref() {
            Some(text) if text.starts_with(key) => key.len(),
            Some(_) | None => 0,
        };
        self
    }

    pub fn at_top_center(mut self) -> Self {
        self.top_center = true;
        self
    }

    /// 게임 화면 위쪽 가운데에 큰 글자로 정한 시간 동안 띄운다.
    pub fn banner(mut self, hold_secs: u32) -> Self {
        self.top_center = true;
        self.large = true;
        self.hold_secs = Some(hold_secs);
        self
    }

    pub(crate) fn rune_ctrl_release_failed() -> Self {
        Self::new(
            "rune-ctrl",
            "키를 자동으로 떼지 못했습니다",
            NoticeLevel::Error,
        )
        .with_detail("왼쪽 Ctrl 키를 한 번 누르세요")
        .with_detail_key("왼쪽 Ctrl")
    }

    pub(crate) fn missing_gem_pob(guide_enabled: bool) -> Self {
        let mut notice = Self::new(GEM_POB_PROMPT_KEY, notice::NO_POB, NoticeLevel::Info);
        if guide_enabled {
            notice.actions = vec![
                NoticeAction::OpenSlotSelect,
                NoticeAction::DismissMissingPob,
            ];
        }
        notice
    }

    pub(crate) fn is_gem_pob_prompt(&self) -> bool {
        self.key == GEM_POB_PROMPT_KEY && self.actions.contains(&NoticeAction::OpenSlotSelect)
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
    pub has_raw_pob: bool,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GuideState {
    Disabled,
    DisabledPendingSelection,
    Running,
    /// 슬롯 선택 요청을 한 번 전달한 뒤에도 선택할 때까지 정지한다.
    PickerRequested,
    Paused,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VendorNotice {
    Hidden,
    WaitingForTown,
    TownVisible,
    Timed { shown: u32 },
}

pub struct Session {
    pack: Arc<DataPack>,
    pub(crate) anoints: (
        Arc<exile_core::anoints::AnointDatabase>,
        exile_core::anoints::LoadStatus,
    ),
    guide: Guide,
    guide_state: GuideState,
    display_cache: RefCell<Option<guide::CachedDisplay>>,
    template_cache: RefCell<guide::ParsedTemplates>,
    pub(crate) bank: SlotBank,
    slot_order: Vec<u8>,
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
    layout_waits_for_area: bool,
    last_observed_area_seed: Option<u64>,
    last_non_town_area: Option<AreaId>,
    vendor_alert: exile_core::settings::VendorAlert,
    vendor_alert_max_level: u32,
    vendor_notice: VendorNotice,
    guide_xp_penalty_enabled: bool,
    current_area_level: Option<u32>,
    /// 슬롯 선택을 기다리는 동안 로그에서 확인한 검색용 레벨.
    selection_level: Option<u32>,
    current_area_safe: bool,
    /// 이번 실행에서 본 지역이 가이드를 숨기는지. None이면 슬롯에 저장된 판단을 쓴다.
    observed_area_hides_guide: Option<bool>,
    guide_peek: bool,
    campaign_timer_enabled: bool,
    campaign_clock: CampaignClock,
    log_paused: bool,
    campaign_since_save: Duration,
    campaign_runs: Vec<CampaignCsv>,
    campaign_best: Option<Vec<u64>>,
    /// 예전 기록을 읽지 못해 최고 기록인지 알 수 없다.
    pub(crate) campaign_history_unreadable: bool,
    other_characters: std::collections::HashSet<String>,
    seen_characters: Vec<String>,
    slot_switch: bool,
    login: Option<follow::Login>,
    /// 마지막 접속 뒤에 지역 줄을 읽었다. 아니면 `last_observed_area`는 다른 캐릭터의 것일 수 있다.
    area_since_login: bool,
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
            text.push_str(&format!(
                "(획득 가능 {yes}, 획득 불가 {no}, 미상 {unknown})"
            ));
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
        NoticeLevel::Success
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
        for (_, runtime) in bank.residents() {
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
            guide_state: if settings.guide.enabled {
                GuideState::Running
            } else {
                GuideState::Disabled
            },
            display_cache: RefCell::default(),
            template_cache: RefCell::default(),
            slot_order: bank.residents().map(|(id, _)| id).collect(),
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
            layout_waits_for_area: false,
            last_observed_area_seed: None,
            last_non_town_area: None,
            vendor_alert: settings.vendor_alert,
            vendor_alert_max_level: settings.vendor_alert_max_level,
            vendor_notice: VendorNotice::Hidden,
            guide_xp_penalty_enabled: settings.guide.enabled && settings.guide.guide_xp_penalty,
            current_area_level: None,
            selection_level: None,
            current_area_safe: false,
            observed_area_hides_guide: None,
            guide_peek: false,
            campaign_timer_enabled: settings.guide.enabled && settings.guide.campaign_timer,
            campaign_clock: CampaignClock::default(),
            log_paused: false,
            campaign_since_save: Duration::ZERO,
            campaign_runs: Vec::new(),
            campaign_best: None,
            campaign_history_unreadable: false,
            other_characters: Default::default(),
            seen_characters: Vec::new(),
            slot_switch: settings.guide.slot_switch,
            login: None,
            area_since_login: false,
        };
        session.refresh_guide_page_warning();
        Ok(session)
    }

    pub fn game(&self) -> Game {
        self.pack.meta.game
    }

    pub(crate) fn guide_enabled(&self) -> bool {
        !matches!(
            self.guide_state,
            GuideState::Disabled | GuideState::DisabledPendingSelection
        )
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

    /// 설정을 읽지 못하면 사용자 가이드 폴더도 몰라 다른 가이드에 진도를 맞춘다. 복원 직후 그렇게
    /// 옮겨진(`dirty`) 슬롯은 이번 실행에 저장하지 않아 설정을 고치면 원래 위치로 돌아온다.
    pub(crate) fn protect_relocated(&mut self) -> Option<UiNotice> {
        let mut slots = Vec::new();
        for (index, &slot) in self.slot_order.iter().enumerate() {
            let runtime = self.bank.slot_mut(slot).expect("occupied slot");
            if runtime.dirty {
                runtime.writable = false;
                slots.push((index + 1).to_string());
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

    pub(crate) fn slot_order(&self) -> &[u8] {
        &self.slot_order
    }

    pub(crate) fn restore_slot_order(&mut self, saved: &[u8]) {
        self.slot_order
            .sort_by_key(|id| saved.iter().position(|n| n == id).unwrap_or(usize::MAX));
    }

    pub(crate) fn slot_rank(&self, slot: u8) -> u8 {
        self.slot_order
            .iter()
            .position(|&id| id == slot)
            .expect("occupied slot") as u8
            + 1
    }

    pub(crate) fn move_slot(&mut self, slot: u8, to: usize) {
        let Some(from) = self.slot_order.iter().position(|&id| id == slot) else {
            return;
        };
        if to < self.slot_order.len() && from.abs_diff(to) == 1 {
            self.slot_order.swap(from, to);
            self.advance_view();
        }
    }

    pub(crate) fn occupied_slots(&self) -> usize {
        self.bank.residents().count()
    }

    /// 저장한 설정 중 세션이 복사해 둔 값을 바꾼다. 가이드 켜기는 재시작으로만 바뀐다.
    pub(crate) fn apply_settings(&mut self, settings: &Settings) {
        let labels = (
            settings.hotkeys.guide_prev.label(),
            settings.hotkeys.guide_next.label(),
        );
        let omni_label = settings.hotkeys.omni.label();
        let lookahead = settings.progress.lookahead_steps as usize;
        if (&self.omni_label, &self.guide_key_labels, self.lookahead)
            != (&omni_label, &labels, lookahead)
        {
            self.omni_label = omni_label;
            self.guide_key_labels = labels;
            self.lookahead = lookahead;
            self.advance_view();
        }
        if (self.vendor_alert, self.vendor_alert_max_level)
            != (settings.vendor_alert, settings.vendor_alert_max_level)
        {
            self.vendor_alert = settings.vendor_alert;
            self.vendor_alert_max_level = settings.vendor_alert_max_level;
            self.clear_vendor_alert();
        }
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
        if !entry.state.is_default_content() || entry.state.progress.last_area.is_some() {
            return false;
        }
        let default_view = visible_steps(&self.guide, &Conditions::default(), None);
        let start = Progress::start(&default_view);
        entry.state.progress.max == start.max && entry.state.progress.display == start.display
    }

    pub(crate) fn slot_delete_action(&self, slot: u8) -> Option<SlotDeleteAction> {
        let entry = self.bank.get(slot).filter(|entry| entry.writable)?;
        if self.occupied_slots() > 1 {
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
                let entry = self.bank.get(number);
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
                                    format!("{profession} | {}막", entry.state.progress.display.act)
                                }
                            } else {
                                let state = &entry.state;
                                let name = [&state.guide_name, &state.character_name]
                                    .into_iter()
                                    .find(|name| !name.is_empty())
                                    .map_or(UNNAMED_BUILD, String::as_str);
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
                        .map(|entry| entry.state.progress.max.act)
                        .filter(|&act| !guide_missing && act > 0),
                    title: entry.map_or_else(String::new, |entry| self.build_title(entry)),
                    character: entry
                        .map(|entry| entry.state.character_name.clone())
                        .filter(|name| !name.is_empty()),
                    level: entry.and_then(|entry| entry.state.last_level),
                    has_pob: entry.is_some_and(|entry| entry.pob.is_some()),
                    has_raw_pob: self.raw_pob(number).is_some(),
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

    fn main_skill_name(&self, pob: &Pob) -> Option<&str> {
        let gem = pob.main_skill(&self.pack)?;
        self.pack.names.gems.get(gem).map(|name| name.ko.as_str())
    }

    /// 슬롯의 PoB 카드에 보이는 이름. 주 스킬과 전직(또는 클래스)을 `/`로 잇는다.
    pub fn pob_title(&self, pob: &Pob) -> String {
        let skill = self.main_skill_name(pob);
        let class = self
            .profession(pob)
            .or_else(|| (!pob.class.as_str().is_empty()).then_some(pob.class.as_str()));
        match (skill, class) {
            (Some(skill), Some(class)) => format!("{skill} / {class}"),
            (Some(name), None) | (None, Some(name)) => name.to_owned(),
            (None, None) => "PoB".into(),
        }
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
        match (self.main_skill_name(pob), self.profession(pob)) {
            (Some(skill), Some(profession)) => format!("{skill} {profession}"),
            (Some(name), None) | (None, Some(name)) => name.to_owned(),
            (None, None) => UNNAMED_BUILD.into(),
        }
    }

    /// 로그에 나온 이름이 내 캐릭터인지. 지금 캐릭터를 아직 모르면 내 캐릭터로 본다.
    /// 슬롯을 바꾸지 않고 다른 캐릭터를 하는 때가 있어 모든 슬롯의 이름과 견준다.
    pub(crate) fn owns_character(&self, name: &str) -> bool {
        self.character_unconfirmed()
            || self.active_state().character_name.is_empty()
            || self
                .bank
                .residents()
                .any(|(_, slot)| slot.state.character_name == name)
    }

    pub(crate) fn can_use_slot_for_omni(&self) -> bool {
        !self.character_unconfirmed() || !self.guide_enabled() || self.guide_missing()
    }

    pub fn active_state(&self) -> &SlotState {
        &self.bank.current().state
    }

    pub fn active_pob(&self) -> Option<&Pob> {
        self.bank.current().pob.as_ref()
    }

    pub(crate) fn active_pob_notes(&self) -> Option<&Arc<PobNotes>> {
        self.bank.current().notes.as_ref()
    }

    pub fn raw_pob(&self, slot: u8) -> Option<&str> {
        self.bank
            .get(slot)?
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
        self.bank.get(slot).map(|runtime| &runtime.state)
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
        if self.bank.get(slot).is_none() {
            return Err(UiNotice::new(
                "slot-missing",
                notice::NO_SLOT,
                NoticeLevel::Error,
            ));
        }
        self.bank.revoke_auto_select();
        if self.bank.active == slot {
            self.confirm_login();
        } else {
            self.stop_campaign_timer();
            self.current_area_level = None;
            self.current_area_safe = false;
            self.activate(slot);
            if let Some(detail) = self.guide_location_detail() {
                self.notices.push(
                    UiNotice::new(
                        "guide-slot-selected",
                        format!("{}번 슬롯을 선택했습니다", self.slot_rank(slot)),
                        NoticeLevel::Info,
                    )
                    .with_detail(detail),
                );
            }
        }
        self.resume_guide();
        Ok(())
    }

    fn activate(&mut self, slot: u8) {
        self.confirm_login();
        self.bank.active = slot;
        self.drop_unseen_peek();
        self.clear_vendor_alert();
        self.refresh_guide_page_warning();
        self.advance_view();
    }

    /// Adds an empty guide and selects it.
    pub fn add_slot(&mut self) -> Result<u8, UiNotice> {
        let slot = self
            .bank
            .create(&self.pack, &self.guide, self.guide_enabled())?;
        self.slot_order.push(slot);
        self.select_slot(slot)?;
        Ok(slot)
    }

    /// Copies `source`'s settings into a free slot with a fresh run. Only copying the active
    /// slot switches to the copy.
    pub fn duplicate_slot(&mut self, source: u8) -> Result<u8, UiNotice> {
        let slot = self
            .bank
            .duplicate(source, &self.pack, &self.guide, self.guide_enabled())?;
        self.slot_order.push(slot);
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
        self.bank
            .begin_import(target, crate::slots::ImportOrigin::Guide, |_| {
                gpui::Task::ready(())
            })
    }

    #[cfg(test)]
    pub(crate) fn import_is_current(&self, token: ImportToken) -> bool {
        self.bank.jobs().any(|job| job.token == token)
    }

    pub fn cancel_import(&mut self, token: ImportToken) {
        self.bank.take_import(token);
    }

    pub fn cancel_imports(&mut self) {
        self.bank.cancel_imports();
    }

    pub fn finish_import(
        &mut self,
        token: ImportToken,
        result: Result<ImportedPob, PobError>,
        stamp: &str,
    ) -> bool {
        let Some(job) = self.bank.take_import(token) else {
            return false;
        };
        match self.apply_import(job, result, stamp) {
            Ok(_) => true,
            Err(notice) => {
                self.notices.push(notice);
                false
            }
        }
    }

    pub(crate) fn apply_import(
        &mut self,
        job: crate::slots::ImportJob,
        result: Result<ImportedPob, PobError>,
        stamp: &str,
    ) -> Result<UiNotice, UiNotice> {
        let token = job.token;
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
        let previous = self.bank.get(token.slot);
        let mut state =
            previous.map_or_else(SlotState::default, |slot| slot.saved_state().into_owned());
        if self.game() == Game::Poe1 {
            state.conditions.bandit = imported.pob.bandit;
        }
        state.skill_set_selection = initial_skill_selection(&imported.pob);
        state.tree_selection = initial_tree_selection(&imported.pob);
        state.tree_stage = state
            .last_level
            .and_then(|level| imported.pob.tree_for_level(level, &state.tree_selection))
            .and_then(|index| u32::try_from(index).ok())
            .unwrap_or_default();
        state.pob = Some(PobRaw {
            raw: imported.raw,
            imported_at: stamp.into(),
        });
        let mut notices = Vec::new();
        let runtime = RuntimeSlot::restore(
            state,
            true,
            (Some(imported.pob), imported.notes),
            &self.pack,
            &self.guide,
            self.guide_enabled(),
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
        runtime.save_retry = previous.and_then(|slot| slot.save_retry);
        if token.is_new {
            self.bank.install_new(token.slot, runtime);
            self.slot_order.push(token.slot);
        } else {
            self.bank.install(token.slot, runtime);
        }
        self.notices.extend(notices);
        if self.bank.active == token.slot {
            self.refresh_guide_page_warning();
            self.advance_view();
            if let Some(detail) = self.guide_location_detail() {
                summary = summary.with_detail(detail);
            }
        }
        Ok(summary)
    }

    pub fn delete_slot(&mut self, slot: u8) -> Result<(), UiNotice> {
        let deleting_active = slot == self.bank.active;
        let clearing_last = self.occupied_slots() == 1;
        self.bank
            .delete(slot, &self.pack, &self.guide, self.guide_enabled())?;
        self.slot_order.retain(|&id| id != slot);
        if clearing_last {
            self.slot_order.push(self.bank.active);
        }
        if deleting_active {
            self.begin_login();
            self.bank.revoke_auto_select();
            self.drop_unseen_peek();
            self.current_area_level = None;
            self.current_area_safe = false;
            self.clear_vendor_alert();
            self.campaign_clock.stop();
            self.campaign_since_save = Duration::ZERO;
            self.refresh_guide_page_warning();
            if clearing_last || self.active_state().character_name.is_empty() {
                self.resume_guide();
            }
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
        self.bank.snapshots(false, Instant::now())
    }

    /// 가져오는 중이거나 파일에 쓰지 못해 앱에만 남은 슬롯이 있다. 저절로 끄거나 다시 시작하면 사라진다.
    pub(crate) fn slots_unsettled(&self) -> bool {
        self.bank.jobs().next().is_some()
            || self
                .bank
                .residents()
                .any(|(_, slot)| slot.save_retry.is_some())
    }

    pub(crate) fn slot_retry_due(&self, now: Instant) -> bool {
        self.bank.residents().any(|(_, slot)| {
            slot.writable && slot.dirty && slot.save_retry.is_some_and(|retry| retry.is_due(now))
        })
    }

    pub(crate) fn finish_slot_save(
        &mut self,
        slot: u8,
        saved: &Result<(), String>,
        now: Instant,
    ) -> SlotSaveFollowUp {
        let Ok(runtime) = self.bank.slot_mut(slot) else {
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
        self.confirm_login();
        self.bank.snapshots(true, Instant::now())
    }

    /// Drain before snapshots so a recreated number's write follows its delete.
    pub fn take_slot_removals(&mut self) -> Vec<SlotRemoval> {
        self.bank.take_removals()
    }
}
