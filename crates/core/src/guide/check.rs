use std::collections::{HashMap, HashSet};

use super::conditions::{Bandit, Conditions, all_combinations};
use super::placeholder::{Piece, TemplateError, parse_template};
use super::schema::{GuideFile, Page, Step, hint_pack_path};
use super::suggest::suggest;
use super::view::{self, Guide, act_number};
use crate::acquire::BuildPlan;
use crate::datapack::{DataPack, Names};
use crate::game::Game;
use crate::ids::{AreaId, OfferId, QuestId, TypedRef};
use crate::patch::PatchVersion;
use crate::{Diagnostic, DiagnosticKind};

/// 단계와 `sub`만 포함하는 페이지당 가이드 파일 줄 상한.
pub const MAX_PAGE_GUIDE_LINES: usize = 8;

#[derive(PartialEq, Eq, Hash)]
enum Missing<'a> {
    Area(&'a AreaId),
    Quest(&'a QuestId),
    Offer(&'a OfferId),
    // refs 원문에는 종류까지 들어 있다.
    Reference(&'a str),
}

type FirstDiagnostic<'a> = HashMap<Missing<'a>, usize>;

struct Sink<'a> {
    file: &'a GuideFile,
    out: &'a mut Vec<Diagnostic>,
}

impl Sink<'_> {
    fn unknown<'a>(
        &mut self,
        first: &mut FirstDiagnostic<'a>,
        key: Missing<'a>,
        path: &str,
        message: String,
        find: impl FnOnce() -> Vec<String>,
    ) {
        // 검사 중에는 진단을 추가만 하므로 추천을 따로 저장할 필요가 없다.
        // 서로 다른 오타가 많아도 색인은 한정된 수의 위치만 기억한다.
        const LIMIT: usize = 128;
        let suggestions = if let Some(&index) = first.get(&key) {
            self.out[index].suggestions.clone()
        } else {
            if first.len() == LIMIT {
                first.clear();
            }
            first.insert(key, self.out.len());
            find()
        };
        self.push(path, DiagnosticKind::UnknownId, message, suggestions);
    }

    fn push(
        &mut self,
        path: &str,
        kind: DiagnosticKind,
        message: String,
        suggestions: Vec<String>,
    ) {
        let (line, column) = self
            .file
            .locations
            .get(path)
            .map_or((1, 1), |l| (l.line, l.column));
        self.out.push(Diagnostic {
            file: self.file.path.clone(),
            line,
            column,
            severity: kind.severity(),
            kind,
            message,
            suggestions,
        });
    }
}

fn combinations_for(
    all: &[Conditions],
    game: Game,
    uses_optionals: bool,
) -> impl Iterator<Item = &Conditions> + Clone {
    all.iter().filter(move |c| {
        (uses_optionals || !c.optionals)
            && (game == Game::Poe1 || (c.bandit == Bandit::None && !c.library))
    })
}

fn describe(c: &Conditions, game: Game, uses_optionals: bool) -> String {
    use std::fmt::Write as _;

    let mut text = if game == Game::Poe2 {
        format!("league_start={}", c.league_start)
    } else {
        format!(
            "bandit={:?}, league_start={}, library={}",
            c.bandit, c.league_start, c.library
        )
    };
    if uses_optionals {
        let _ = write!(text, ", optionals={}", c.optionals);
    }
    text
}

fn act_file_number(file: &GuideFile) -> Option<u8> {
    file.path.file_name()?.to_str().and_then(act_number)
}

fn candidates<'a>(names: &'a Names, r: &TypedRef) -> Vec<(&'a str, &'a str, &'a str)> {
    match r {
        TypedRef::Area(_) => names
            .areas
            .iter()
            .map(|(i, e)| (i.as_str(), &*e.en, &*e.ko))
            .collect(),
        TypedRef::Quest(_) => names
            .quests
            .iter()
            .map(|(i, e)| (i.as_str(), &*e.en, &*e.ko))
            .collect(),
        TypedRef::Npc(_) => names
            .npcs
            .iter()
            .map(|(i, e)| (i.as_str(), &*e.en, &*e.ko))
            .collect(),
        TypedRef::Gem(_) => names
            .gems
            .iter()
            .map(|(i, e)| (i.as_str(), &*e.en, &*e.ko))
            .collect(),
        TypedRef::Monster(_) => names
            .monsters
            .iter()
            .map(|(i, e)| (i.as_str(), &*e.en, &*e.ko))
            .collect(),
    }
}

fn check_step<'a>(
    sink: &mut Sink<'_>,
    first: &mut FirstDiagnostic<'a>,
    base: &str,
    step: &'a Step,
    pack: &DataPack,
) {
    let names = &pack.names;

    if step.id.as_str().is_empty() {
        sink.push(
            &format!("{base}.id"),
            DiagnosticKind::Parse,
            "진행 위치를 저장하려면 단계 ID가 필요합니다".into(),
            Vec::new(),
        );
    }

    if pack.meta.game == Game::Poe2 {
        for (field, present) in [
            ("bandit", step.when.bandit.is_some()),
            ("library", step.when.library.is_some()),
        ] {
            if present {
                sink.push(
                    &format!("{base}.when.{field}"),
                    DiagnosticKind::Parse,
                    format!("PoE2 가이드에서는 '{field}' 조건을 쓸 수 없습니다"),
                    Vec::new(),
                );
            }
        }
    }

    if let Some(quest) = &step.quest
        && !names.quests.contains_key(quest)
    {
        sink.unknown(
            first,
            Missing::Quest(quest),
            &format!("{base}.quest"),
            "알 수 없는 퀘스트 Id입니다".into(),
            || {
                suggest(
                    quest.as_str(),
                    names
                        .quests
                        .iter()
                        .map(|(i, e)| (i.as_str(), &*e.en, &*e.ko)),
                )
            },
        );
    }

    let mut offers = HashSet::new();
    for (n, offer) in step.reward_offers.iter().enumerate() {
        if !offers.insert(offer) {
            sink.push(
                &format!("{base}.reward_offers[{n}]"),
                DiagnosticKind::DuplicateRewardOffer,
                "같은 단계에 보상 제안 ID가 두 번 들어 있습니다".into(),
                Vec::new(),
            );
            continue;
        }
        if !pack.quest_rewards.offers.contains_key(offer) {
            sink.unknown(
                first,
                Missing::Offer(offer),
                &format!("{base}.reward_offers[{n}]"),
                "알 수 없는 보상 제안 Id입니다".into(),
                || {
                    let rows = pack.quest_rewards.offers.iter().map(|(i, o)| {
                        let (en, ko) = names
                            .quests
                            .get(&o.quest)
                            .map_or((i.as_str(), i.as_str()), |q| (&*q.en, &*q.ko));
                        (i.as_str(), en, ko)
                    });
                    suggest(offer.as_str(), rows)
                },
            );
        }
    }

    for (name, value) in &step.refs {
        let path = format!("{base}.refs.{name}");
        match TypedRef::parse(value) {
            Err(_) => sink.push(
                &path,
                DiagnosticKind::KindMismatch,
                "refs 항목의 종류 또는 Id가 올바르지 않습니다".into(),
                Vec::new(),
            ),
            Ok(r) if !names.contains(&r) => {
                sink.unknown(
                    first,
                    Missing::Reference(value),
                    &path,
                    format!("알 수 없는 {} Id입니다", r.kind()),
                    || suggest(r.id(), candidates(names, &r).into_iter()),
                );
            }
            Ok(_) => {}
        }
    }

    let fields = std::iter::once((format!("{base}.text"), step.text.as_str())).chain(
        step.sub
            .iter()
            .enumerate()
            .map(|(n, s)| (format!("{base}.sub[{n}]"), s.as_str())),
    );
    let mut has_hint = false;
    for (path, text) in fields {
        match parse_template(text) {
            Err(error) => {
                let detail = match error {
                    TemplateError::UnknownIcon { at, .. } => {
                        format!("알 수 없는 아이콘 이름 (위치 {at})")
                    }
                    TemplateError::UnknownParticle { at, .. } => {
                        format!("알 수 없는 조사 (위치 {at})")
                    }
                    TemplateError::Unclosed { .. }
                    | TemplateError::EmptyName { .. }
                    | TemplateError::StrayClose { .. }
                    | TemplateError::EmptyQuestItem { .. }
                    | TemplateError::EmptyHint { .. } => error.to_string(),
                };
                sink.push(
                    &path,
                    DiagnosticKind::Parse,
                    format!("문장 자리표시가 올바르지 않습니다: {detail}"),
                    Vec::new(),
                );
            }
            Ok(pieces) => {
                for piece in &pieces {
                    match piece {
                        Piece::Slot { name, .. } if !step.refs.contains_key(name) => sink.push(
                            &path,
                            DiagnosticKind::MissingPlaceholder,
                            "문장 자리표시에 해당하는 refs가 없습니다".into(),
                            Vec::new(),
                        ),
                        Piece::Hint(_) => {
                            has_hint = true;
                            if step.hint.is_none() {
                                sink.push(
                                    &path,
                                    DiagnosticKind::MissingPlaceholder,
                                    "이미지 가이드 강조에는 같은 단계의 hint가 필요합니다".into(),
                                    Vec::new(),
                                );
                            }
                        }
                        Piece::Text(_)
                        | Piece::Icon(_)
                        | Piece::Slot { .. }
                        | Piece::QuestItem(_) => {}
                    }
                }
            }
        }
    }
    if let Some(name) = &step.hint {
        let path = format!("{base}.hint");
        if !has_hint {
            sink.push(
                &path,
                DiagnosticKind::MissingPlaceholder,
                "hint가 있는 단계에는 {@hint:글} 강조가 필요합니다".into(),
                Vec::new(),
            );
        }
        match hint_pack_path(name) {
            None => sink.push(
                &path,
                DiagnosticKind::Parse,
                "hint에는 경로 없이 이미지 가이드 파일 이름만 쓸 수 있습니다".into(),
                Vec::new(),
            ),
            Some(relative) if !pack.dir.join(&relative).is_file() => sink.push(
                &path,
                DiagnosticKind::UnknownId,
                "팩에 hint의 그림 파일이 없습니다".into(),
                Vec::new(),
            ),
            Some(_) => {}
        }
    }
}

fn check_page<'a>(
    sink: &mut Sink<'_>,
    first: &mut FirstDiagnostic<'a>,
    base: &str,
    page: &'a Page,
    names: &Names,
) {
    if page.steps.is_empty() {
        sink.push(
            &format!("{base}.area"),
            DiagnosticKind::EmptySection,
            "페이지에 단계가 없습니다".to_owned(),
            Vec::new(),
        );
    }
    if !names.areas.contains_key(&page.area) {
        sink.unknown(
            first,
            Missing::Area(&page.area),
            &format!("{base}.area"),
            "알 수 없는 지역 Id입니다".into(),
            || {
                suggest(
                    page.area.as_str(),
                    names
                        .areas
                        .iter()
                        .map(|(i, e)| (i.as_str(), &*e.en, &*e.ko)),
                )
            },
        );
    }
}

fn check_page_lengths<'a>(
    guide: &Guide,
    build: Option<&BuildPlan>,
    combos: impl Iterator<Item = &'a Conditions>,
    describe: impl Fn(&Conditions) -> String,
    out: &mut Vec<Diagnostic>,
) {
    let mut overlong = HashMap::new();
    for c in combos {
        let steps = view::visible_steps(guide, c, build);
        let mut start = 0;
        while start < steps.len() {
            let page = view::page(&steps, start);
            let lines: usize = steps[page.clone()]
                .iter()
                .map(|visible| 1 + visible.step.sub.len())
                .sum();
            if lines > MAX_PAGE_GUIDE_LINES {
                overlong
                    .entry(std::ptr::from_ref(steps[start].step))
                    .or_insert((lines, c));
            }
            start = page.end;
        }
    }
    if overlong.is_empty() {
        return;
    }

    for file in &guide.files {
        let mut sink = Sink { file, out };
        for (s, section) in file.sections.iter().enumerate() {
            for (p, page) in section.pages.iter().enumerate() {
                for (t, first) in page.steps.iter().enumerate() {
                    if let Some((lines, c)) = overlong.remove(&std::ptr::from_ref(first)) {
                        sink.push(
                            &format!("section[{s}].page[{p}].step[{t}].id"),
                            DiagnosticKind::PageTooLong,
                            format!(
                                "{}막 가이드 페이지가 {lines}줄입니다 (최대 {MAX_PAGE_GUIDE_LINES}줄). 조건: {}",
                                file.meta.act, describe(c)
                            ),
                            Vec::new(),
                        );
                    }
                }
            }
        }
    }
}

pub fn check(guide: &Guide, pack: &DataPack) -> Vec<Diagnostic> {
    check_impl(guide, pack, None, None)
}

pub fn check_with_build(guide: &Guide, pack: &DataPack, build: &BuildPlan) -> Vec<Diagnostic> {
    check_impl(guide, pack, Some(build), None)
}

/// 획득 계획을 적용한 뒤 새 위치에서 생긴 페이지 길이 경고만 돌려준다.
pub fn build_page_warnings(guide: &Guide, game: Game, build: &BuildPlan) -> Vec<Diagnostic> {
    let all = all_combinations();
    let uses_optionals = guide.uses_optionals();
    let combos = combinations_for(&all, game, uses_optionals);
    let mut pages = guide
        .files
        .iter()
        .flat_map(|file| &file.sections)
        .flat_map(|section| &section.pages);
    // 획득 계획은 선택 보상 단계만 숨긴다. 각 페이지의 첫 표시 단계가 남으면
    // 페이지 병합과 경고 위치가 그대로이고 줄 수는 늘지 않는다.
    let optional_reward = |step: &Step| step.optional && !step.reward_offers.is_empty();
    if !pages.any(|page| {
        page.steps.iter().any(optional_reward)
            && combos.clone().any(|c| {
                page.steps
                    .iter()
                    .find(|step| step.when.matches(c))
                    .is_some_and(optional_reward)
            })
    }) {
        return Vec::new();
    }

    let describe = |c: &Conditions| describe(c, game, uses_optionals);
    let mut warnings = Vec::new();
    check_page_lengths(guide, Some(build), combos.clone(), describe, &mut warnings);
    if warnings.is_empty() {
        return warnings;
    }
    let mut baseline = Vec::new();
    check_page_lengths(guide, None, combos, describe, &mut baseline);
    let locations: HashSet<_> = baseline
        .iter()
        .map(|d| (&d.file, d.line, d.column))
        .collect();
    warnings.retain(|d| !locations.contains(&(&d.file, d.line, d.column)));
    sorted_diagnostics(warnings)
}

pub(super) fn check_impl(
    guide: &Guide,
    pack: &DataPack,
    build: Option<&BuildPlan>,
    user_dir: Option<&std::path::Path>,
) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let pack_patch = match pack.patch() {
        Ok(p) => Some(p),
        Err(_) => {
            out.push(Diagnostic {
                file: pack.dir.join("meta.json"),
                line: 1,
                column: 1,
                severity: crate::Severity::Error,
                kind: DiagnosticKind::Parse,
                message: "데이터 팩 patch에 유효한 패치 번호가 필요합니다".into(),
                suggestions: Vec::new(),
            });
            None
        }
    };
    let game = pack.meta.game;
    let uses_optionals = guide.uses_optionals();
    let describe = |c: &Conditions| describe(c, game, uses_optionals);
    let all = all_combinations();
    let combos = combinations_for(&all, game, uses_optionals);
    let combo_count = combos.clone().count();
    let mut acts: HashSet<u8> = HashSet::new();
    let mut step_ids: HashMap<&str, (&GuideFile, u32)> = HashMap::new();
    let mut suggestions = FirstDiagnostic::new();

    // 중복 오류가 사용자 사본을 가리키도록 검사할 때만 팩 원본을 먼저 본다.
    let pack_guide = pack.dir.join("guide");
    let mut files: Vec<_> = guide.files.iter().collect();
    files.sort_by_key(|file| file.path.parent() != Some(pack_guide.as_path()));
    for file in files {
        let mut sink = Sink {
            file,
            out: &mut out,
        };

        if let Some(pack_patch) = &pack_patch {
            match PatchVersion::parse(&file.meta.datapack_min) {
                Ok(min) if min.league_numbers(game) > pack_patch.league_numbers(game) => {
                    sink.push(
                        "meta.datapack_min",
                        DiagnosticKind::Parse,
                        format!(
                            "이 가이드는 데이터 팩 {} 이상이 필요한데 현재 팩은 {}입니다",
                            min, pack_patch
                        ),
                        Vec::new(),
                    );
                    continue;
                }
                Ok(_) => {}
                Err(_) => {
                    sink.push(
                        "meta.datapack_min",
                        DiagnosticKind::Parse,
                        "datapack_min에 유효한 패치 번호가 필요합니다".into(),
                        Vec::new(),
                    );
                    continue;
                }
            }
        }

        if !acts.insert(file.meta.act) {
            sink.push(
                "meta.act",
                DiagnosticKind::DuplicateId,
                format!("막 번호 {}인 파일이 둘 이상입니다", file.meta.act),
                Vec::new(),
            );
        }

        if file.sections.is_empty() {
            sink.push(
                "meta.act",
                DiagnosticKind::EmptySection,
                "가이드 파일에 구간이 없습니다".to_owned(),
                Vec::new(),
            );
        }
        for (s, section) in file.sections.iter().enumerate() {
            let sbase = format!("section[{s}]");
            let empty_in: Vec<_> = combos
                .clone()
                .filter(|c| {
                    !section
                        .pages
                        .iter()
                        .flat_map(|page| &page.steps)
                        .any(|step| step.when.matches(c))
                })
                .collect();
            if !empty_in.is_empty() {
                let message = if section.pages.is_empty() {
                    "구간에 페이지가 없습니다".into()
                } else if empty_in.len() == combo_count {
                    "구간에 어떤 조건에서도 보이는 단계가 없습니다".into()
                } else {
                    let list: Vec<String> = empty_in.into_iter().map(describe).collect();
                    format!(
                        "구간에 보이는 단계가 없는 조건이 있습니다: {}",
                        list.join("; ")
                    )
                };
                sink.push(
                    &format!("{sbase}.id"),
                    DiagnosticKind::EmptySection,
                    message,
                    Vec::new(),
                );
            }
            for (p, page) in section.pages.iter().enumerate() {
                let pbase = format!("{sbase}.page[{p}]");
                check_page(&mut sink, &mut suggestions, &pbase, page, &pack.names);
                for (t, step) in page.steps.iter().enumerate() {
                    let base = format!("{pbase}.step[{t}]");
                    let here = file
                        .locations
                        .get(&format!("{base}.id"))
                        .map_or(1, |l| l.line);
                    match step_ids.get(step.id.as_str()) {
                        Some((other, first_line)) => {
                            let first = act_file_number(other).map_or_else(
                                || format!("{first_line}줄"),
                                |act| format!("act-{act}.toml:{first_line}"),
                            );
                            let conflict = other.path != file.path
                                && user_dir.is_some_and(|dir| {
                                    other.path.starts_with(dir) && file.path.starts_with(dir)
                                });
                            sink.push(
                                &format!("{base}.id"),
                                if conflict {
                                    DiagnosticKind::ConflictingCopies
                                } else {
                                    DiagnosticKind::DuplicateId
                                },
                                format!("같은 단계 ID가 {first}에도 있습니다"),
                                Vec::new(),
                            );
                        }
                        None => {
                            step_ids.insert(step.id.as_str(), (file, here));
                        }
                    }
                    check_step(&mut sink, &mut suggestions, &base, step, pack);
                }
            }
        }
    }

    if let Some(file) = guide.files.first() {
        let empty_in: Vec<String> = combos
            .clone()
            .filter(|c| {
                !guide
                    .files
                    .iter()
                    .flat_map(|f| &f.sections)
                    .flat_map(|section| &section.pages)
                    .flat_map(|page| &page.steps)
                    .any(|step| step.when.matches(c))
            })
            .map(describe)
            .collect();
        if !empty_in.is_empty() {
            Sink {
                file,
                out: &mut out,
            }
            .push(
                "meta.act",
                DiagnosticKind::EmptySection,
                format!(
                    "가이드 전체에 보이는 단계가 없는 조건이 있습니다: {}",
                    empty_in.join("; ")
                ),
                Vec::new(),
            );
        }
    }

    check_page_lengths(guide, build, combos, describe, &mut out);
    sorted_diagnostics(out)
}

fn sorted_diagnostics(mut out: Vec<Diagnostic>) -> Vec<Diagnostic> {
    out.sort_by(|a, b| {
        (&a.file, a.line, a.column, a.kind as u8, &a.message).cmp(&(
            &b.file,
            b.line,
            b.column,
            b.kind as u8,
            &b.message,
        ))
    });
    out.dedup();
    out
}
