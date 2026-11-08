//! 가이드 경로를 지역 이벤트로 만들고 진행 모델의 표시 위치를 검사한다.
//!
//! `lookahead_steps`는 진행 모델과 같이 연속된 지역 구간 수다. 재생은 수동 이동
//! 없이 시작하며, 지역 이벤트마다 10,000ms를 흘려 수동 이동 대기와 분리한다.

use std::collections::BTreeMap;

use crate::datapack::{AreaEntry, DataPack};
use crate::guide::{Conditions, Guide, VisibleStep, all_combinations, visible_steps};
use crate::ids::{AreaId, StepId};
use crate::log::LogEvent;
use crate::progress::Progress;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Variant {
    Plain,
    TownRoundTrip,
    Reentry,
}

/// 보이는 단계의 지역을 순서대로 내고, 연속된 같은 지역은 한 번만 낸다.
/// 마을 왕복은 현재 지역이 마을이 아니고 해당 막의 첫 `is_town` 지역이 있을 때만 끼운다.
pub fn guide_walk(
    view: &[VisibleStep<'_>],
    areas: &BTreeMap<AreaId, AreaEntry>,
    variant: Variant,
) -> Vec<LogEvent> {
    let mut events = Vec::new();
    let mut last_area = None;
    for visible in view {
        let Some(area) = visible.step.target_area.as_ref() else {
            continue;
        };
        if last_area == Some(area) {
            continue;
        }
        events.push(LogEvent::AreaGenerated {
            level: 1,
            area: area.clone(),
        });
        match variant {
            Variant::Plain => {}
            Variant::TownRoundTrip => {
                if !areas.get(area).is_some_and(|entry| entry.is_town)
                    && let Some((town, _)) = areas
                        .iter()
                        .find(|(_, entry)| entry.act == visible.act && entry.is_town)
                {
                    events.push(LogEvent::AreaGenerated {
                        level: 1,
                        area: town.clone(),
                    });
                    events.push(LogEvent::AreaGenerated {
                        level: 1,
                        area: area.clone(),
                    });
                }
            }
            Variant::Reentry => events.push(LogEvent::AreaGenerated {
                level: 1,
                area: area.clone(),
            }),
        }
        last_area = Some(area);
    }
    events
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplayFailure {
    pub variant: Variant,
    pub step: StepId,
    pub area: AreaId,
}

/// 지역 이벤트 처리 뒤 표시 단계가 그 지역을 가리키지 않는 경우를 모은다.
/// `view`는 `Progress::start`와 같이 비어 있지 않아야 한다. 다른 로그는 무시한다.
pub fn replay(
    events: &[LogEvent],
    view: &[VisibleStep<'_>],
    areas: &BTreeMap<AreaId, AreaEntry>,
    lookahead_steps: usize,
    variant: Variant,
) -> Vec<ReplayFailure> {
    let mut progress = Progress::start(view);
    let mut now = 0_u32;
    let mut failures = Vec::new();
    for event in events {
        let LogEvent::AreaGenerated { area, .. } = event else {
            continue;
        };
        now = now.wrapping_add(10_000);
        progress.on_area(area, now, view, areas, lookahead_steps);
        let display = view
            .iter()
            .find(|visible| visible.step.id == progress.display.step)
            .expect("진행 모델의 표시 단계는 현재 목록에 있어야 합니다");
        if display.step.target_area.as_ref() != Some(area) {
            failures.push(ReplayFailure {
                variant,
                step: progress.display.step.clone(),
                area: area.clone(),
            });
        }
    }
    failures
}

/// 조건 16가지마다 기본 경로, 마을 왕복, 재진입을 검사한다.
/// 각 조건의 보이는 목록은 비어 있지 않아야 한다.
pub fn replay_all(
    guide: &Guide,
    pack: &DataPack,
    lookahead_steps: usize,
) -> Vec<(Conditions, ReplayFailure)> {
    let mut failures = Vec::new();
    for conditions in all_combinations() {
        let view = visible_steps(guide, &conditions);
        for variant in [Variant::Plain, Variant::TownRoundTrip, Variant::Reentry] {
            let events = guide_walk(&view, &pack.names.areas, variant);
            failures.extend(
                replay(&events, &view, &pack.names.areas, lookahead_steps, variant)
                    .into_iter()
                    .map(|failure| (conditions, failure)),
            );
        }
    }
    failures
}
