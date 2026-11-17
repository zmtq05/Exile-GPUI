//! GPUI-free session: ordered inputs, Korean name rendering and slot snapshots.
//! Character names stay in slot state and never enter notices or logs.

use std::{collections::HashSet, sync::Arc};

use exile_core::{
    datapack::DataPack,
    guide::{Guide, Icon, page, parse_template, render, visible_steps},
    ids::AreaId,
    input::{Action, ActionKey, ActionPhase},
    log::LogEvent,
    patch::{PatchMatch, PatchVersion, compare},
    progress::{Progress, ProgressChange, ProgressNotice},
    settings::Settings,
    state::{SlotProgress, SlotState, store::to_json_bytes},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PatchState {
    Unknown,
    Same,
    Hotfix(String),
    DifferentMinor { pack: String, log: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeAction {
    ResetCopy { act: u8 },
    KeepCopy { act: u8 },
}

impl NoticeAction {
    pub fn label(self) -> &'static str {
        match self {
            Self::ResetCopy { .. } => "기본으로 되돌리기",
            Self::KeepCopy { .. } => "사본 유지",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiNotice {
    pub key: String,
    pub text: String,
    pub actions: Vec<NoticeAction>,
}

impl UiNotice {
    pub fn new(key: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            text: text.into(),
            actions: Vec::new(),
        }
    }
}

/// 표시 페이지의 한 단계.
#[derive(Debug, Clone, PartialEq)]
pub struct DisplayedLine {
    pub text: String,
    pub sub: Vec<String>,
    pub icons: Vec<Icon>,
}

/// 표시 위치가 든 페이지 전체. `step_id`는 페이지 첫 단계다.
#[derive(Debug, Clone, PartialEq)]
pub struct DisplayedStep {
    pub act: u8,
    pub step_id: String,
    pub lines: Vec<DisplayedLine>,
    pub recommended_level: Option<u32>,
    pub target_area: Option<String>,
}

pub struct Session {
    pack: Arc<DataPack>,
    guide: Guide,
    pub slot_no: u8,
    slot: SlotState,
    slot_writable: bool,
    progress: Progress,
    lookahead: usize,
    patch: PatchState,
    notices: Vec<UiNotice>,
    off_route: Option<AreaId>,
    last_area: Option<AreaId>,
    dirty: bool,
    seen_hotfixes: HashSet<String>,
}

impl Session {
    /// Reject guides with no visible steps before creating progress.
    pub fn new(
        pack: Arc<DataPack>,
        guide: Guide,
        slot_no: u8,
        slot: SlotState,
        slot_writable: bool,
        settings: &Settings,
    ) -> Result<Session, UiNotice> {
        let view = visible_steps(&guide, &slot.conditions);
        if view.is_empty() {
            return Err(UiNotice::new(
                "empty-guide",
                "현재 조건에 보이는 가이드 단계가 없습니다",
            ));
        }
        let mut progress = match &slot.progress {
            Some(saved) => Progress {
                max: saved.max.clone(),
                display: saved.display.clone(),
                last_area: saved.last_area.clone(),
                last_manual_at: None,
            },
            None => Progress::start(&view),
        };
        let change = progress.relocate(&view);
        let mut session = Session {
            last_area: progress.last_area.clone(),
            pack,
            guide,
            slot_no,
            slot,
            slot_writable,
            progress,
            lookahead: settings.progress.lookahead_steps as usize,
            patch: PatchState::Unknown,
            notices: Vec::new(),
            off_route: None,
            dirty: false,
            seen_hotfixes: HashSet::new(),
        };
        session.apply_change(change);
        Ok(session)
    }

    /// 빈 표시 목록은 거부하고, 사라진 진행 위치만 새 가이드에 맞춰 옮긴다.
    pub fn reload_guide(&mut self, guide: Guide) -> Result<(), UiNotice> {
        let view = visible_steps(&guide, &self.slot.conditions);
        if view.is_empty() {
            return Err(UiNotice::new(
                "guide-reload",
                "현재 조건에 보이는 가이드 단계가 없습니다",
            ));
        }
        let change = self.progress.relocate(&view);
        self.guide = guide;
        self.apply_change(change);
        Ok(())
    }

    pub fn apply_action(&mut self, a: Action, now: u32) {
        let view = visible_steps(&self.guide, &self.slot.conditions);
        let change = match (a.key, a.phase) {
            (ActionKey::GuideNext, ActionPhase::Short) => self.progress.next(&view, now),
            (ActionKey::GuidePrev, ActionPhase::Short) => self.progress.prev(&view, now),
            (ActionKey::GuideNext, ActionPhase::Long) => self.progress.fast_forward(&view),
            (ActionKey::GuidePrev, ActionPhase::Long) => self.progress.reset(&view),
            _ => return,
        };
        self.apply_change(change);
    }

    pub fn apply_log(&mut self, e: &LogEvent, now: u32) {
        match e {
            LogEvent::AreaGenerated { area, .. } => {
                let view = visible_steps(&self.guide, &self.slot.conditions);
                let change =
                    self.progress
                        .on_area(area, now, &view, &self.pack.names.areas, self.lookahead);
                if self.last_area.as_ref() != Some(area) {
                    self.last_area = Some(area.clone());
                    self.dirty = true;
                    self.off_route = None;
                }
                self.apply_change(change);
            }
            LogEvent::LevelUp { character, .. } => {
                if self.slot.character_name.is_empty() {
                    self.slot.character_name.clone_from(character);
                    self.dirty = true;
                } else if self.slot.character_name != *character {
                    self.notices.push(UiNotice::new(
                        "different-character",
                        "다른 캐릭터가 레벨업했습니다",
                    ));
                }
            }
            LogEvent::WebRoot { patch } => self.apply_start_patch(Some(patch)),
        }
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
        self.patch = match compare(&pack_version, &log_version) {
            PatchMatch::Same => PatchState::Same,
            PatchMatch::HotfixOnly => {
                if self.seen_hotfixes.insert(log.to_owned()) {
                    self.notices.push(UiNotice::new(
                        format!("patch-hotfix:{log}"),
                        "게임과 데이터 팩의 핫픽스 버전이 다릅니다",
                    ));
                }
                PatchState::Hotfix(log.to_owned())
            }
            PatchMatch::DifferentMinor => PatchState::DifferentMinor {
                pack: self.pack.meta.patch.clone(),
                log: log.to_owned(),
            },
        };
    }

    pub fn displayed(&self) -> DisplayedStep {
        let view = visible_steps(&self.guide, &self.slot.conditions);
        let i = view
            .iter()
            .position(|v| v.step.id == self.progress.display.step)
            .expect("session positions are relocated before use");
        let steps = &view[page(&view, i)];
        let first = &steps[0];
        let lines = steps
            .iter()
            .map(|visible| {
                let step = visible.step;
                let render = |text: &str| {
                    render(
                        &parse_template(text).expect("session guide templates must be validated"),
                        &step.refs,
                        &self.pack.names,
                    )
                };
                DisplayedLine {
                    text: render(&step.text),
                    sub: step.sub.iter().map(|text| render(text)).collect(),
                    icons: step.icons.clone(),
                }
            })
            .collect();
        DisplayedStep {
            act: first.act,
            step_id: first.step.id.0.clone(),
            lines,
            recommended_level: steps.iter().find_map(|v| v.step.recommended_level),
            target_area: first
                .step
                .target_area
                .as_ref()
                .and_then(|area| self.pack.names.areas.get(area))
                .map(|entry| entry.ko.clone()),
        }
    }

    pub fn max_and_display(&self) -> (String, String) {
        (
            self.progress.max.step.0.clone(),
            self.progress.display.step.0.clone(),
        )
    }

    pub fn patch_state(&self) -> &PatchState {
        &self.patch
    }

    pub fn take_notices(&mut self) -> Vec<UiNotice> {
        std::mem::take(&mut self.notices)
    }

    /// 진행 모델이 마지막으로 처리한 지역이다. 슬롯 저장용 복제 필드와 구분한다.
    pub fn last_area(&self) -> Option<&AreaId> {
        self.progress.last_area.as_ref()
    }

    pub fn off_route(&self) -> Option<&AreaId> {
        self.off_route.as_ref()
    }

    pub fn take_slot_save(&mut self) -> Option<Vec<u8>> {
        if !self.dirty || !self.slot_writable {
            return None;
        }
        self.slot.progress = Some(SlotProgress {
            max: self.progress.max.clone(),
            display: self.progress.display.clone(),
            last_area: self.last_area.clone(),
        });
        let bytes = to_json_bytes(&self.slot);
        self.dirty = false;
        Some(bytes)
    }

    /// 종료 시 진행이 바뀌지 않았어도 마지막 스냅샷을 저장 큐에 보낸다.
    pub fn final_slot_save(&mut self) -> Option<Vec<u8>> {
        self.dirty = true;
        self.take_slot_save()
    }

    fn apply_change(&mut self, change: ProgressChange) {
        self.dirty |= change.max_changed || change.display_changed;
        let (key, text) = match change.notice {
            None => return,
            Some(ProgressNotice::OffRoute(area)) => {
                self.off_route = Some(area);
                return;
            }
            Some(ProgressNotice::StartReached) => ("start-reached", "가이드의 처음입니다".into()),
            Some(ProgressNotice::EndReached) => ("end-reached", "가이드의 마지막입니다".into()),
            Some(ProgressNotice::NoTarget) => {
                ("no-target", "현재 지역의 다음 단계가 없습니다".into())
            }
            Some(ProgressNotice::Relocated) => (
                "relocated",
                format!(
                    "가이드가 바뀌어 {}막 처음으로 옮겼습니다",
                    self.progress.display.act
                ),
            ),
        };
        self.notices.push(UiNotice::new(key, text));
    }
}
