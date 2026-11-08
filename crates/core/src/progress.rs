//! 가이드 진행 위치와 지역 이벤트 처리.
//!
//! 모든 함수는 비어 있지 않은 `view`를 전제로 한다. 빈 목록은 가이드 검사에서
//! 거부하고 호출자가 막아야 한다. 조건이나 가이드가 바뀌면 이동 전에 `relocate`를
//! 호출해 저장된 단계 Id를 현재 목록에 맞춘다.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::datapack::AreaEntry;
use crate::guide::VisibleStep;
use crate::ids::{AreaId, StepId};

pub const MANUAL_HOLD_MS: u32 = 2000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepPos {
    pub step: StepId,
    pub act: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Progress {
    pub max: StepPos,
    pub display: StepPos,
    pub last_area: Option<AreaId>,
    pub last_manual_at: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProgressNotice {
    OffRoute(AreaId),
    StartReached,
    EndReached,
    NoTarget,
    Relocated,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProgressChange {
    pub max_changed: bool,
    pub display_changed: bool,
    pub notice: Option<ProgressNotice>,
}

impl StepPos {
    fn from_visible(step: &VisibleStep<'_>) -> Self {
        Self {
            step: step.step.id.clone(),
            act: step.act,
        }
    }

    fn set(&mut self, step: &VisibleStep<'_>) -> bool {
        if self.step == step.step.id && self.act == step.act {
            return false;
        }
        self.step.0.clone_from(&step.step.id.0);
        self.act = step.act;
        true
    }

    fn index(&self, view: &[VisibleStep<'_>]) -> usize {
        view.iter()
            .position(|v| v.step.id == self.step)
            .expect("이동 전에 relocate로 단계 Id를 현재 목록에 맞춰야 합니다")
    }

    fn relocate(&mut self, view: &[VisibleStep<'_>]) -> bool {
        if view.iter().any(|v| v.step.id == self.step) {
            return false;
        }
        let first = view.iter().find(|v| v.act == self.act).unwrap_or(&view[0]);
        self.set(first)
    }
}

impl Progress {
    /// 첫 보이는 단계에서 시작한다. `view`는 비어 있지 않아야 한다.
    pub fn start(view: &[VisibleStep<'_>]) -> Progress {
        Self {
            max: StepPos::from_visible(&view[0]),
            display: StepPos::from_visible(&view[0]),
            last_area: None,
            last_manual_at: None,
        }
    }

    /// 없어진 Id를 해당 막의 첫 단계로 옮긴다. `view`는 비어 있지 않아야 한다.
    pub fn relocate(&mut self, view: &[VisibleStep<'_>]) -> ProgressChange {
        let max_changed = self.max.relocate(view);
        let display_changed = self.display.relocate(view);
        ProgressChange {
            max_changed,
            display_changed,
            notice: (max_changed || display_changed).then_some(ProgressNotice::Relocated),
        }
    }

    /// 지역 진입을 처리한다. `view`는 비어 있지 않아야 한다.
    ///
    /// 현재 지역 재진입은 뒤로 찾고, 표시가 완료 위치보다 앞서면 표시에서 구간을 센다.
    /// 다음 구간의 마을은 표시만 옮기며, 완료 위치 바로 다음 단계일 때만 둘 다 옮긴다.
    pub fn on_area(
        &mut self,
        area: &AreaId,
        now: u32,
        view: &[VisibleStep<'_>],
        areas: &BTreeMap<AreaId, AreaEntry>,
        lookahead_steps: usize,
    ) -> ProgressChange {
        if self.last_area.as_ref() == Some(area) {
            return ProgressChange::default();
        }
        match &mut self.last_area {
            Some(last) => last.0.clone_from(&area.0),
            None => self.last_area = Some(area.clone()),
        }
        if self
            .last_manual_at
            .is_some_and(|t| now.wrapping_sub(t) < MANUAL_HOLD_MS)
        {
            return ProgressChange::default();
        }

        let m = self.max.index(view);
        let d = self.display.index(view);
        if view[m].step.target_area.as_ref() != Some(area) || d > m {
            let base = if d > m { d } else { m };
            let is_town = areas.get(area).is_some_and(|entry| entry.is_town);
            let mut segment = 0;
            for i in base + 1..view.len() {
                if view[i].step.target_area != view[i - 1].step.target_area {
                    segment += 1;
                }
                if segment > lookahead_steps {
                    break;
                }
                if segment == 0 {
                    continue;
                }
                let candidate = &view[i];
                if candidate.step.target_area.as_ref() == Some(area)
                    && (!is_town || !candidate.step.passing)
                {
                    if is_town && i != m + 1 {
                        return ProgressChange {
                            display_changed: self.display.set(candidate),
                            ..ProgressChange::default()
                        };
                    }
                    return self.move_to(candidate);
                }
                if is_town {
                    break;
                }
            }
        }
        if let Some(step) = view[..=m]
            .iter()
            .rfind(|v| v.step.target_area.as_ref() == Some(area))
        {
            return ProgressChange {
                display_changed: self.display.set(step),
                ..ProgressChange::default()
            };
        }
        ProgressChange {
            notice: Some(ProgressNotice::OffRoute(area.clone())),
            ..ProgressChange::default()
        }
    }

    /// 표시 위치의 다음 단계로 수동 이동한다. `view`는 비어 있지 않아야 한다.
    pub fn next(&mut self, view: &[VisibleStep<'_>], now: u32) -> ProgressChange {
        let i = self.display.index(view);
        if i + 1 == view.len() {
            return ProgressChange {
                notice: Some(ProgressNotice::EndReached),
                ..ProgressChange::default()
            };
        }
        self.last_manual_at = Some(now);
        self.move_to(&view[i + 1])
    }

    /// 표시 위치의 이전 단계로 수동 이동한다. `view`는 비어 있지 않아야 한다.
    pub fn prev(&mut self, view: &[VisibleStep<'_>], now: u32) -> ProgressChange {
        let i = self.display.index(view);
        if i == 0 {
            return ProgressChange {
                notice: Some(ProgressNotice::StartReached),
                ..ProgressChange::default()
            };
        }
        self.last_manual_at = Some(now);
        self.move_to(&view[i - 1])
    }

    /// 표시 위치 뒤에서 현재 지역의 첫 단계를 찾는다. `view`는 비어 있지 않아야 한다.
    pub fn fast_forward(&mut self, view: &[VisibleStep<'_>]) -> ProgressChange {
        if let Some(area) = &self.last_area {
            let i = self.display.index(view);
            if let Some(step) = view[i + 1..]
                .iter()
                .find(|v| v.step.target_area.as_ref() == Some(area))
            {
                self.last_manual_at = None;
                return self.move_to(step);
            }
        }
        ProgressChange {
            notice: Some(ProgressNotice::NoTarget),
            ..ProgressChange::default()
        }
    }

    /// 첫 단계로 돌아가 수동 이동 대기를 해제한다. `view`는 비어 있지 않아야 한다.
    pub fn reset(&mut self, view: &[VisibleStep<'_>]) -> ProgressChange {
        self.last_manual_at = None;
        self.move_to(&view[0])
    }

    fn move_to(&mut self, step: &VisibleStep<'_>) -> ProgressChange {
        ProgressChange {
            max_changed: self.max.set(step),
            display_changed: self.display.set(step),
            notice: None,
        }
    }
}
