//! 가이드 전체(`Guide`), 파일 읽기, 조건에 맞는 단계 목록.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};

use super::conditions::Conditions;
use super::parse_file;
use super::schema::{GuideFile, Step};
use crate::acquire::{AcquireLine, BuildPlan, Source};
use crate::datapack::AreaEntry;
use crate::ids::AreaId;
use crate::{Diagnostic, DiagnosticKind, Severity};

#[derive(Debug, Clone, PartialEq)]
pub struct Guide {
    pub files: Vec<GuideFile>,
}

impl Guide {
    /// `meta.act` 오름차순으로 정렬한다.
    pub fn new(mut files: Vec<GuideFile>) -> Guide {
        files.sort_by_key(|f| f.meta.act);
        Guide { files }
    }
}

/// 가이드 사본과 팩 원본이 공유하는 `act-N.toml` 파일명의 양수 막 번호.
pub fn act_number(name: &str) -> Option<u8> {
    let n = name.strip_prefix("act-")?.strip_suffix(".toml")?;
    if n.starts_with('0') || !n.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    n.parse().ok()
}

/// 폴더 안의 `act-N.toml` 파일을 `N` 오름차순으로 돌려준다. 폴더가 없으면 빈 목록.
pub fn guide_files_in(dir: &Path) -> Vec<PathBuf> {
    act_files_in(dir)
        .into_iter()
        .map(|(_, path)| path)
        .collect()
}

pub(crate) fn act_files_in(dir: &Path) -> Vec<(u8, PathBuf)> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found: Vec<_> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let act = act_number(entry.file_name().to_str()?)?;
            let path = entry.path();
            path.is_file().then_some((act, path))
        })
        .collect();
    found.sort_unstable_by_key(|(act, _)| *act);
    found
}

/// 파일마다 읽고, 진단은 모두 모은다. 읽기 실패는 그 파일의 `Parse` 진단(줄 1)이다.
pub fn read_guide_files(paths: &[PathBuf]) -> Result<Guide, Vec<Diagnostic>> {
    let mut files = Vec::new();
    let mut diagnostics = Vec::new();
    for path in paths {
        match fs::read_to_string(path) {
            Ok(text) => match parse_file(path, &text) {
                Ok(file) => files.push(file),
                Err(d) => diagnostics.extend(d),
            },
            Err(e) => diagnostics.push(Diagnostic {
                file: path.clone(),
                line: 1,
                column: 1,
                severity: Severity::Error,
                kind: DiagnosticKind::Parse,
                message: format!("가이드 파일을 읽을 수 없습니다: {e}"),
                suggestions: Vec::new(),
            }),
        }
    }
    if diagnostics.is_empty() {
        Ok(Guide::new(files))
    } else {
        Err(diagnostics)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct VisibleStep<'a> {
    pub act: u8,
    pub section_id: &'a str,
    pub step: &'a Step,
    /// 획득 대상이 없는 필수 보상 단계는 남겨 두되 건너뜀으로 표시한다.
    pub skipped: bool,
    /// 이 단계가 `quest`의 첫 보이는 단계라서, reward offer가 없는 퀘스트의 판매 줄을 받는다.
    pub quest_anchor: bool,
    pub build: Option<&'a BuildPlan>,
}

impl<'a> VisibleStep<'a> {
    /// 가이드의 offer 순서와 각 계획 줄 순서를 유지하는 대여 순회.
    fn offer_lines(&self) -> impl Iterator<Item = &'a AcquireLine> {
        let build = self.build;
        self.step.reward_offers.iter().flat_map(move |offer| {
            build
                .and_then(|build| build.lines_by_offer.get(offer))
                .into_iter()
                .flatten()
        })
    }

    /// offer 줄(가이드 offer 순서) 뒤에, 퀘스트 anchor 단계라면 그 퀘스트의 판매 줄이 온다.
    pub fn acquisition_lines(&self) -> impl Iterator<Item = &'a AcquireLine> {
        let build = self.build;
        let quest = self.step.quest.as_ref().filter(|_| self.quest_anchor);
        self.offer_lines().chain(
            build
                .zip(quest)
                .and_then(|(build, quest)| build.lines_by_quest.get(quest))
                .into_iter()
                .flatten(),
        )
    }
}

/// 파일·구간·단계 순서. 획득 계획이 없으면 `when` 조건만 적용한다.
pub fn visible_steps<'a>(
    guide: &'a Guide,
    c: &Conditions,
    build: Option<&'a BuildPlan>,
) -> Vec<VisibleStep<'a>> {
    let mut out = Vec::new();
    // 같은 quest를 가진 단계가 여러 개면 판매 줄은 가이드 순서상 첫 "보이는" 단계 하나만 받는다
    // (`when`으로 걸러지거나 숨겨진 단계는 제외). 단계 수·페이지·건너뜀 판정은 바뀌지 않는다.
    let mut anchored = BTreeSet::new();
    for file in &guide.files {
        for section in &file.sections {
            for step in section.steps.iter().filter(|s| s.when.matches(c)) {
                let mut visible = VisibleStep {
                    act: file.meta.act,
                    section_id: &section.id,
                    step,
                    skipped: false,
                    quest_anchor: false,
                    build,
                };
                visible.skipped = build.is_some()
                    && !step.reward_offers.is_empty()
                    && visible.offer_lines().next().is_none();
                if !visible.skipped || !step.optional {
                    visible.quest_anchor = step
                        .quest
                        .as_ref()
                        .is_some_and(|quest| anchored.insert(quest));
                    out.push(visible);
                }
            }
        }
    }
    out
}

/// 표시할 offer 누락과 팩에 anchor가 없는 판매 선택을 게임 Id로만 진단한다.
pub fn validate_acquire_anchors(guide: &Guide, build: &BuildPlan) -> Vec<String> {
    let steps = || {
        guide
            .files
            .iter()
            .flat_map(|file| &file.sections)
            .flat_map(|section| &section.steps)
    };
    let mut diagnostics = Vec::new();
    for (offer, lines) in &build.lines_by_offer {
        if !lines.is_empty() && !steps().any(|step| step.reward_offers.contains(offer)) {
            diagnostics.push(format!("획득 안내 anchor 누락: offer:{offer}"));
        }
    }
    for gem in build
        .gems
        .values()
        .filter(|gem| !gem.skipped && !gem.acquired)
    {
        if let Some(selected) = &gem.selected
            && selected.source == Source::Vendor
        {
            let is_line = |line: &&AcquireLine| {
                line.gem == gem.gem && line.source == Source::Vendor && line.npc == selected.npc
            };
            let by_offer = build.lines_by_offer.values().flatten().any(|l| is_line(&l));
            let by_quest = build
                .lines_by_quest
                .get(&selected.quest)
                .is_some_and(|lines| lines.iter().any(|l| is_line(&l)))
                && steps().any(|step| step.quest.as_ref() == Some(&selected.quest));
            if !by_offer && !by_quest {
                diagnostics.push(format!(
                    "판매 안내 anchor 누락: gem:{} quest:{} npc:{}",
                    gem.gem, selected.quest, selected.npc
                ));
            }
        }
    }
    diagnostics
}

/// 구매 줄 하나를 붙일 단계의 뷰 인덱스. 원래 막의 선택은 이월해도 바뀌지 않는다.
pub fn purchase_marker(
    view: &[VisibleStep<'_>],
    build: &BuildPlan,
    areas: &BTreeMap<AreaId, AreaEntry>,
    act: u8,
) -> Option<usize> {
    let start = view.partition_point(|step| step.act < act);
    let tail = &view[start..];
    let act_view = &tail[..tail.partition_point(|step| step.act == act)];
    if act_view.is_empty() {
        return None;
    }

    let mut offers = BTreeSet::new();
    let mut quests = BTreeSet::new();
    for candidate in build
        .gems
        .values()
        .flat_map(|gem| gem.purchase_candidates(act))
    {
        if let Some(offer) = build.vendor_offers_by_quest.get(&candidate.quest) {
            offers.insert(offer);
        } else {
            quests.insert(&candidate.quest);
        }
    }
    if offers.is_empty() && quests.is_empty() {
        return None;
    }

    let anchor = act_view.iter().position(|visible| {
        let step = visible.step;
        step.reward_offers
            .iter()
            .any(|offer| offers.contains(offer))
            || step
                .quest
                .as_ref()
                .is_some_and(|quest| quests.contains(quest))
    });
    Some(
        start
            + anchor.unwrap_or_else(|| {
                let first_town = act_view.iter().position(|visible| {
                    visible
                        .step
                        .target_area
                        .as_ref()
                        .and_then(|area| areas.get(area))
                        .is_some_and(|area| area.is_town)
                });
                page(act_view, first_town.unwrap_or(0)).end - 1
            }),
    )
}

/// `i`가 든 페이지의 범위. 페이지는 `target_area`가 같은 보이는 단계가 이어진 묶음이고,
/// 화면에 한 번에 보이며 진행과 수동 이동의 단위다. 변환기는 지역을 떠나는 줄(`➞ 다음 지역`)을
/// 떠나는 지역에 두므로, 한 페이지는 "그 지역에서 할 일 + 다음 지역으로 가기"가 된다.
pub fn page(view: &[VisibleStep<'_>], i: usize) -> Range<usize> {
    let area = &view[i].step.target_area;
    let start = view[..i]
        .iter()
        .rposition(|v| &v.step.target_area != area)
        .map_or(0, |p| p + 1);
    let end = view[i..]
        .iter()
        .position(|v| &v.step.target_area != area)
        .map_or(view.len(), |p| i + p);
    start..end
}
