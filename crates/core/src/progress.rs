//! 진행 단위는 페이지(`guide::page`)다. 저장 위치는 페이지 첫 단계 Id이며, 페이지 중간 Id가
//! 들어와도 그 페이지로 본다. 가이드 없이 시작할 수 있지만, 이동·재배치는 비어 있지 않은
//! `view`가 필요하므로 호출자가 빈 목록을 막아야 한다. 조건이나 가이드가 바뀌면 이동 전에
//! `relocate`를 호출해 저장된 단계 Id를 현재 목록에 맞춘다.

use std::collections::BTreeMap;
use std::ops::Range;

use serde::{Deserialize, Serialize};

use crate::datapack::AreaEntry;
use crate::guide::{Guide, VisibleStep, page};
use crate::ids::{AreaId, StepId};

pub const MANUAL_HOLD_MS: u32 = 2000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepPos {
    pub step: StepId,
    pub act: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Progress {
    pub max: StepPos,
    pub display: StepPos,
    pub last_area: Option<AreaId>,
    #[serde(skip)]
    pub last_manual_at: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProgressNotice {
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

    fn find_index(&self, view: &[VisibleStep<'_>]) -> Option<usize> {
        view.iter().position(|v| v.step.id == self.step)
    }

    pub(crate) fn index(&self, view: &[VisibleStep<'_>]) -> usize {
        self.find_index(view)
            .expect("이동 전에 relocate로 단계 Id를 현재 목록에 맞춰야 합니다")
    }

    pub fn page(&self, view: &[VisibleStep<'_>]) -> Range<usize> {
        if view.is_empty() {
            return 0..0;
        }
        page(view, self.index(view))
    }

    fn target<'a, 'g>(&self, view: &'a [VisibleStep<'g>]) -> &'a VisibleStep<'g> {
        self.find_index(view)
            .map(|i| &view[i])
            .or_else(|| view.iter().find(|v| v.act == self.act))
            .unwrap_or(&view[0])
    }

    fn relocate_after_filter(&mut self, guide: &Guide, view: &[VisibleStep<'_>]) {
        if self.find_index(view).is_some() {
            return;
        }
        let mut following = view.iter().peekable();
        let mut preceding = None;
        for file in &guide.files {
            for page in file.sections.iter().flat_map(|section| &section.pages) {
                for step in &page.steps {
                    if step.id == self.step {
                        let next = following.peek().copied();
                        let same_page = |v: &&VisibleStep<'_>| std::ptr::eq(v.page, page);
                        let anchor = next
                            .filter(same_page)
                            .or(preceding.filter(same_page))
                            .or(next)
                            .or(preceding)
                            .expect("보이는 단계가 있어야 합니다");
                        self.set(anchor);
                        return;
                    }
                    if following.peek().is_some_and(|v| std::ptr::eq(v.step, step)) {
                        preceding = following.next();
                    }
                }
            }
        }
        self.set(self.target(view));
    }
}

impl Default for Progress {
    fn default() -> Self {
        Self::start(&[])
    }
}

impl Progress {
    pub(crate) fn is_empty(&self) -> bool {
        !self.has_position() && self.last_area.is_none()
    }

    /// 첫 보이는 단계에서 시작한다. 가이드가 없으면 위치가 없다.
    pub fn start(view: &[VisibleStep<'_>]) -> Progress {
        let first = view.first().map_or_else(
            || StepPos {
                step: StepId(String::new()),
                act: 0,
            },
            StepPos::from_visible,
        );
        Self {
            max: first.clone(),
            display: first,
            last_area: None,
            last_manual_at: None,
        }
    }

    /// 같은 Id의 막 번호를 갱신하고, 사라진 Id만 해당 막의 첫 단계로 옮긴다.
    pub fn relocate(&mut self, view: &[VisibleStep<'_>]) -> ProgressChange {
        let display = self.display.target(view);
        let moved = self.has_position() && self.display.step != display.step.id;
        ProgressChange {
            max_changed: self.max.set(self.max.target(view)),
            display_changed: self.display.set(display),
            notice: moved.then_some(ProgressNotice::Relocated),
        }
    }

    /// 같은 가이드에 필터를 다시 적용한다. 숨은 단계만 재배치하며 `view`는 비어 있지 않아야 한다.
    pub fn relocate_after_filter(&mut self, guide: &Guide, view: &[VisibleStep<'_>]) {
        self.max.relocate_after_filter(guide, view);
        self.display.relocate_after_filter(guide, view);
    }

    pub fn has_position(&self) -> bool {
        !self.display.step.0.is_empty()
    }

    /// 지역 진입을 처리한다. `view`는 비어 있지 않아야 한다.
    ///
    /// 완료·표시 위치 중 뒤쪽 페이지부터 앞보기 개수만큼의 페이지를 본다.
    /// 1. 바로 다음 페이지의 `area`이면 그 페이지로 넘어간다(마을 포함).
    /// 2. 마을은 1번이 아니면 현재 지역이 이어지는 페이지를 건너뛴 바로 다음 페이지만 본다. 마을이 아니어도
    ///    현재 페이지가 아는 지역(페이지 `area`, 보이는 단계가 `refs`로 가리키는 지역)이면 우회로 보고 그대로 둔다.
    /// 3. 그 밖에는 `area`인 첫 페이지로 따라잡는다. 현재 지역이 이어지는 페이지는 앞보기 개수에 세지 않는다.
    ///    이전 페이지 지역에 다시 들어가도 표시는 뒤로 가지 않는다.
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

        if lookahead_steps == 0 {
            return ProgressChange::default();
        }
        let current = page(view, self.max.index(view).max(self.display.index(view)));
        let Some(next) = view.get(current.end) else {
            return ProgressChange::default();
        };
        if &next.page.area == area {
            return self.move_to(next);
        }
        let current_area = &view[current.start].page.area;
        let mut start = current.end;
        while view
            .get(start)
            .is_some_and(|v| &v.page.area == current_area)
        {
            start = page(view, start).end;
        }
        let is_town = areas.get(area).is_some_and(|entry| entry.is_town);
        if is_town {
            return view
                .get(start)
                .filter(|v| &v.page.area == area)
                .map_or_else(ProgressChange::default, |next| self.move_to(next));
        }
        let known = current_area == area
            || view[current].iter().any(|v| {
                v.step
                    .refs
                    .values()
                    .any(|value| value.strip_prefix("area:") == Some(area.as_str()))
            });
        if known {
            return ProgressChange::default();
        }
        for _ in 0..lookahead_steps {
            let Some(candidate) = view.get(start) else {
                break;
            };
            if &candidate.page.area == area {
                return self.move_to(candidate);
            }
            start = page(view, start).end;
        }
        ProgressChange::default()
    }

    /// 표시 위치의 다음 페이지로 수동 이동한다. `view`는 비어 있지 않아야 한다.
    pub fn next(&mut self, view: &[VisibleStep<'_>], now: u32) -> ProgressChange {
        let next = self.display.page(view).end;
        if next == view.len() {
            return ProgressChange {
                notice: Some(ProgressNotice::EndReached),
                ..ProgressChange::default()
            };
        }
        self.last_manual_at = Some(now);
        self.move_to(&view[next])
    }

    /// 표시 위치의 이전 페이지로 수동 이동한다. `view`는 비어 있지 않아야 한다.
    pub fn prev(&mut self, view: &[VisibleStep<'_>], now: u32) -> ProgressChange {
        let i = self.display.page(view).start;
        if i == 0 {
            return ProgressChange {
                notice: Some(ProgressNotice::StartReached),
                ..ProgressChange::default()
            };
        }
        self.last_manual_at = Some(now);
        self.move_to(&view[page(view, i - 1).start])
    }

    /// 표시 페이지 뒤에서 현재 지역의 첫 페이지를 찾는다. `view`는 비어 있지 않아야 한다.
    pub fn fast_forward(
        &mut self,
        view: &[VisibleStep<'_>],
        area: Option<&AreaId>,
    ) -> ProgressChange {
        if let Some(area) = area {
            let after = self.display.page(view).end;
            if let Some(step) = view[after..].iter().find(|v| &v.page.area == area) {
                self.last_manual_at = None;
                return self.move_to(step);
            }
        }
        ProgressChange {
            notice: Some(ProgressNotice::NoTarget),
            ..ProgressChange::default()
        }
    }

    /// 첫 페이지로 돌아가 수동 이동 대기를 해제한다. `view`는 비어 있지 않아야 한다.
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
