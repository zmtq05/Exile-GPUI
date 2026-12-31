//! `lookahead_steps`는 진행 모델과 같이 페이지 수다. 재생은 수동 이동
//! 없이 시작하며, 지역 이벤트마다 10,000ms를 흘려 수동 이동 대기와 분리한다.

use std::cell::OnceCell;
use std::collections::{BTreeMap, HashMap};

use crate::datapack::{AreaEntry, DataPack};
use crate::guide::conditions::combinations_for;
use crate::guide::{Conditions, Guide, VisibleStep, all_combinations, page, visible_steps};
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
    // 같은 막에서는 마을이 없다는 결과도 재사용한다.
    let mut last_town = None;
    let town_for = |act| match last_town {
        Some((previous, town)) if previous == act => town,
        _ => {
            let town = first_town(areas, act);
            last_town = Some((act, town));
            town
        }
    };
    walk_areas(view, areas, variant, town_for, |area| {
        events.push(LogEvent::AreaGenerated {
            level: 1,
            area: area.clone(),
            seed: None,
        });
    });
    events
}

fn first_town(areas: &BTreeMap<AreaId, AreaEntry>, act: u8) -> Option<&AreaId> {
    areas
        .iter()
        .find_map(|(id, entry)| (entry.act == act && entry.is_town).then_some(id))
}

fn walk_areas<'a>(
    view: &[VisibleStep<'_>],
    areas: &BTreeMap<AreaId, AreaEntry>,
    variant: Variant,
    mut town_for: impl FnMut(u8) -> Option<&'a AreaId>,
    mut visit: impl FnMut(&AreaId),
) {
    let mut last_area = None;
    for visible in view {
        let area = &visible.page.area;
        if last_area == Some(area) {
            continue;
        }
        visit(area);
        match variant {
            Variant::Plain => {}
            Variant::TownRoundTrip => {
                if !areas.get(area).is_some_and(|entry| entry.is_town)
                    && let Some(town) = town_for(visible.act)
                {
                    visit(town);
                    visit(area);
                }
            }
            Variant::Reentry => visit(area),
        }
        last_area = Some(area);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplayFailure {
    pub variant: Variant,
    pub step: StepId,
    pub area: AreaId,
}

struct ReplayIndex<'a> {
    first_step: HashMap<&'a StepId, usize>,
    first_area: HashMap<&'a AreaId, usize>,
}

impl<'a> ReplayIndex<'a> {
    fn new(view: &[VisibleStep<'a>]) -> Self {
        let mut first_step = HashMap::with_capacity(view.len());
        let mut first_area = HashMap::new();
        for (i, visible) in view.iter().enumerate() {
            first_step.entry(&visible.step.id).or_insert(i);
            first_area.entry(&visible.page.area).or_insert(i);
        }
        Self {
            first_step,
            first_area,
        }
    }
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
    let mut advance = replay_step(view, None, areas, lookahead_steps, variant);
    let mut failures = Vec::new();
    for event in events {
        if let LogEvent::AreaGenerated { area, .. } = event
            && let Some(failure) = advance(area)
        {
            failures.push(failure);
        }
    }
    failures
}

fn replay_step<'g>(
    view: &[VisibleStep<'g>],
    positions: Option<&OnceCell<ReplayIndex<'g>>>,
    areas: &BTreeMap<AreaId, AreaEntry>,
    lookahead_steps: usize,
    variant: Variant,
) -> impl FnMut(&AreaId) -> Option<ReplayFailure> {
    let mut progress = Progress::start(view);
    let mut start = 0;
    let mut index = 0;
    let mut now = 0_u32;
    move |area| {
        now = now.wrapping_add(10_000);
        // 수동 이동이 없는 재생은 완료와 표시 위치가 같아 현재 페이지부터만 보면 된다.
        let change = progress.on_area(area, now, &view[start..], areas, lookahead_steps);
        if change.display_changed {
            // 중복 Id도 진행 모델과 같이 전체 목록의 첫 단계로 찾는다.
            index = if let Some(cache) = positions {
                cache.get_or_init(|| ReplayIndex::new(view)).first_step[&progress.display.step]
            } else {
                view.iter()
                    .position(|v| v.step.id == progress.display.step)
                    .expect("진행 모델의 표시 단계는 현재 목록에 있어야 합니다")
            };
            start = page(view, index).start;
        }
        if &view[index].page.area == area {
            return None;
        }
        let detour = variant == Variant::TownRoundTrip
            && (areas.get(area).is_some_and(|entry| entry.is_town)
                || match positions.and_then(OnceCell::get) {
                    Some(p) => p.first_area.get(area).is_some_and(|&first| first <= index),
                    None => view[..index].iter().any(|v| &v.page.area == area),
                });
        (!detour).then(|| ReplayFailure {
            variant,
            step: progress.display.step.clone(),
            area: area.clone(),
        })
    }
}

/// 가이드 조건 조합마다 기본 경로, 마을 왕복, 재진입을 검사한다.
/// 각 조건의 보이는 목록은 비어 있지 않아야 한다.
pub fn replay_all(
    guide: &Guide,
    pack: &DataPack,
    lookahead_steps: usize,
) -> Vec<(Conditions, ReplayFailure)> {
    let mut failures = Vec::new();
    let areas = &pack.names.areas;
    let mut towns = BTreeMap::new();
    let mut town_for = |act| *towns.entry(act).or_insert_with(|| first_town(areas, act));
    let all = all_combinations();
    for &conditions in combinations_for(&all, pack.meta.game, guide.uses_optionals()) {
        let view = visible_steps(guide, &conditions, None);
        // 조건마다 세 경로가 같은 목록을 쓴다. 첫 이동 때만 색인을 만든다.
        let index = OnceCell::new();
        for variant in [Variant::Plain, Variant::TownRoundTrip, Variant::Reentry] {
            let mut advance = replay_step(&view, Some(&index), areas, lookahead_steps, variant);
            walk_areas(&view, areas, variant, &mut town_for, |area| {
                if let Some(failure) = advance(area) {
                    failures.push((conditions, failure));
                }
            });
        }
    }
    failures
}
