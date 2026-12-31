use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::{fs, io};

use super::conditions::Conditions;
use super::parse_file;
use super::schema::{GuideFile, Page, Step};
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

    pub fn uses_optionals(&self) -> bool {
        self.files
            .iter()
            .flat_map(|file| &file.sections)
            .flat_map(|section| &section.pages)
            .flat_map(|page| &page.steps)
            .any(|step| step.when.optionals.is_some())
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
    let mut found: Vec<_> = act_file_entries(entries).filter_map(Result::ok).collect();
    found.sort_unstable_by_key(|(act, _)| *act);
    found
}

pub fn try_guide_files_in(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let mut found = act_file_entries(fs::read_dir(dir)?).collect::<io::Result<Vec<_>>>()?;
    found.sort_unstable_by_key(|(act, _)| *act);
    Ok(found.into_iter().map(|(_, path)| path).collect())
}

pub fn try_guide_acts_in(dir: &Path) -> io::Result<Vec<u8>> {
    act_file_entries(fs::read_dir(dir)?)
        .map(|entry| entry.map(|(act, _)| act))
        .collect()
}

pub(super) fn act_file_entries(
    entries: fs::ReadDir,
) -> impl Iterator<Item = io::Result<(u8, PathBuf)>> {
    entries.filter_map(|entry| {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => return Some(Err(error)),
        };
        let mut name = entry.file_name();
        if cfg!(windows) {
            name.make_ascii_lowercase();
        }
        let act = act_number(name.to_str()?)?;
        let path = entry.path();
        match fs::metadata(&path) {
            Ok(metadata) => metadata.is_file().then_some(Ok((act, path))),
            Err(error) => Some(Err(error)),
        }
    })
}

/// 파일마다 읽고, 진단은 모두 모은다. 잘못된 UTF-8은 문법 오류와 구분 없이 파일 내용 오류로 알린다.
pub fn read_guide_files(paths: &[PathBuf]) -> Result<Guide, Vec<Diagnostic>> {
    let mut files = Vec::new();
    let mut diagnostics = Vec::new();
    for path in paths {
        match read_guide_file(path, |_| {}) {
            Ok(file) => files.push(file),
            Err(errors) => diagnostics.extend(errors),
        }
    }
    if diagnostics.is_empty() {
        Ok(Guide::new(files))
    } else {
        Err(diagnostics)
    }
}

pub(super) fn read_guide_file(
    path: &Path,
    on_read: impl FnOnce(&[u8]),
) -> Result<GuideFile, Vec<Diagnostic>> {
    let failed = |kind| {
        vec![Diagnostic {
            file: path.to_owned(),
            line: 1,
            column: 1,
            severity: Severity::Error,
            kind,
            message: "가이드 파일을 읽을 수 없습니다".to_owned(),
            suggestions: Vec::new(),
        }]
    };
    let bytes = fs::read(path).map_err(|_| failed(DiagnosticKind::ReadBlocked))?;
    on_read(&bytes);
    let text = str::from_utf8(&bytes).map_err(|_| failed(DiagnosticKind::Parse))?;
    parse_file(path, text)
}

#[derive(Debug, Clone, Copy)]
pub struct VisibleStep<'a> {
    pub act: u8,
    pub page: &'a Page,
    block: usize,
    pub step: &'a Step,
    /// 획득 대상이 없는 필수 보상 단계는 남겨 두되 건너뜀으로 표시한다.
    pub skipped: bool,
    /// 이 단계가 `quest`의 첫 보이는 단계라서, reward offer가 없는 퀘스트의 판매 줄을 받는다.
    pub quest_anchor: bool,
    pub build: Option<&'a BuildPlan>,
}

impl<'a> VisibleStep<'a> {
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

/// 파일·구간·페이지·단계 순서. 획득 계획이 없으면 `when` 조건만 적용한다.
pub fn visible_steps<'a>(
    guide: &'a Guide,
    c: &Conditions,
    build: Option<&'a BuildPlan>,
) -> Vec<VisibleStep<'a>> {
    let mut out = Vec::new();
    let mut anchored = BTreeSet::new();
    let mut block = 0;
    for file in &guide.files {
        for section in &file.sections {
            let mut last_visible: Option<&Page> = None;
            let mut hidden_since = false;
            for page in &section.pages {
                let start = out.len();
                for step in page.steps.iter().filter(|s| s.when.matches(c)) {
                    let mut visible = VisibleStep {
                        act: file.meta.act,
                        page,
                        block,
                        step,
                        skipped: false,
                        quest_anchor: false,
                        build,
                    };
                    visible.skipped = build.is_some_and(|build| {
                        !step.reward_offers.is_empty()
                            && visible.offer_lines().next().is_none()
                            // 이월된 젬의 현재 막 판매처는 최초 획득 계획의 보상 줄에 없다.
                            && !build
                                .purchase_candidates(visible.act)
                                .filter_map(|candidate| candidate.anchor.as_ref())
                                .any(|offer| step.reward_offers.contains(offer))
                    });
                    if !visible.skipped || !step.optional {
                        visible.quest_anchor = step
                            .quest
                            .as_ref()
                            .is_some_and(|quest| anchored.insert(quest));
                        out.push(visible);
                    }
                }
                if out.len() == start {
                    hidden_since = last_visible.is_some();
                    continue;
                }
                if hidden_since && last_visible.is_some_and(|last| last.area == page.area) {
                    for visible in &mut out[start..] {
                        visible.block = block - 1;
                    }
                } else {
                    block += 1;
                }
                last_visible = Some(page);
                hidden_since = false;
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
            .flat_map(|section| &section.pages)
            .flat_map(|page| &page.steps)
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
            let is_line = |line: &AcquireLine| {
                line.gem == gem.gem && line.source == Source::Vendor && line.npc == selected.npc
            };
            let by_offer = build.lines_by_offer.values().flatten().any(is_line);
            let by_quest = build
                .lines_by_quest
                .get(&selected.quest)
                .is_some_and(|lines| lines.iter().any(is_line))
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
    for candidate in build.purchase_candidates(act) {
        if let Some(offer) = &candidate.anchor {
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
                    areas
                        .get(&visible.page.area)
                        .is_some_and(|area| area.is_town)
                });
                page(act_view, first_town.unwrap_or(0)).end - 1
            }),
    )
}

/// `i`가 속한 페이지의 보이는 단계 범위. 페이지는 작성된 `[[section.page]]`이고, 사이에 조건으로 숨은
/// 페이지가 있던 같은 지역의 인접 페이지는 하나로 합쳐 본다. 빈 페이지는 목록에 나타나지 않는다.
pub fn page(view: &[VisibleStep<'_>], i: usize) -> Range<usize> {
    let same = |v: &&VisibleStep<'_>| v.block == view[i].block;
    let start = i - view[..i].iter().rev().take_while(same).count();
    let end = i + view[i..].iter().take_while(same).count();
    start..end
}

pub fn page_starts(view: &[VisibleStep<'_>]) -> Vec<usize> {
    let mut starts = Vec::new();
    let mut start = 0;
    while start < view.len() {
        starts.push(start);
        start = page(view, start).end;
    }
    starts
}

/// 현재 페이지에 렌더링되는 단계 순서대로 첫 그림을 찾는다.
pub fn first_picture_hint<'a>(page: &[VisibleStep<'a>]) -> Option<&'a str> {
    page.iter().find_map(|visible| visible.step.hint.as_deref())
}
