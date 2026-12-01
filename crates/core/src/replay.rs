//! 가이드 경로를 지역 이벤트로 만들고 진행 모델의 표시 위치를 검사한다.
//!
//! `lookahead_steps`는 진행 모델과 같이 페이지 수다. 재생은 수동 이동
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

/// 보이는 페이지의 `area`를 순서대로 내고, 연속된 같은 지역은 한 번만 낸다.
/// 마을 왕복은 현재 지역이 마을이 아니고 해당 막의 첫 `is_town` 지역이 있을 때만 끼운다.
pub fn guide_walk(
    view: &[VisibleStep<'_>],
    areas: &BTreeMap<AreaId, AreaEntry>,
    variant: Variant,
) -> Vec<LogEvent> {
    let mut events = Vec::new();
    let mut last_area = None;
    for visible in view {
        let area = &visible.page.area;
        if last_area == Some(area) {
            continue;
        }
        events.push(LogEvent::AreaGenerated {
            level: 1,
            area: area.clone(),
            seed: None,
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
                        seed: None,
                    });
                    events.push(LogEvent::AreaGenerated {
                        level: 1,
                        area: area.clone(),
                        seed: None,
                    });
                }
            }
            Variant::Reentry => events.push(LogEvent::AreaGenerated {
                level: 1,
                area: area.clone(),
                seed: None,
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

/// 지역 이벤트 처리 뒤 표시 페이지가 그 지역이 아닌 경우를 모은다.
/// 마을 왕복 변형에서 마을 이벤트와 이미 지난 지역으로의 복귀는 우회라서 표시가 그대로여도 된다.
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
        let index = view
            .iter()
            .position(|visible| visible.step.id == progress.display.step)
            .expect("진행 모델의 표시 단계는 현재 목록에 있어야 합니다");
        let on_area = &view[index].page.area == area;
        let detour = variant == Variant::TownRoundTrip
            && (areas.get(area).is_some_and(|entry| entry.is_town)
                || view[..=index].iter().any(|v| &v.page.area == area));
        if !on_area && !detour {
            failures.push(ReplayFailure {
                variant,
                step: progress.display.step.clone(),
                area: area.clone(),
            });
        }
    }
    failures
}

/// 가이드 조건 조합마다 기본 경로, 마을 왕복, 재진입을 검사한다.
/// 각 조건의 보이는 목록은 비어 있지 않아야 한다.
pub fn replay_all(
    guide: &Guide,
    pack: &DataPack,
    lookahead_steps: usize,
) -> Vec<(Conditions, ReplayFailure)> {
    let mut failures = Vec::new();
    let uses_optionals = guide.uses_optionals();
    for conditions in all_combinations()
        .into_iter()
        .filter(|c| uses_optionals || !c.optionals)
    {
        let view = visible_steps(guide, &conditions, None);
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
