//! 가이드 검사. 데이터 팩 `check`/`pack` 명령과 앱의 가이드 읽기가 함께 쓴다.

use std::collections::{HashMap, HashSet};

use super::conditions::{Conditions, all_combinations};
use super::placeholder::{Piece, parse_template};
use super::schema::{GuideFile, Step};
use super::suggest::suggest;
use super::view::{Guide, page, visible_steps};
use crate::datapack::{DataPack, Names};
use crate::game::Game;
use crate::ids::{OfferId, TypedRef};
use crate::patch::PatchVersion;
use crate::{Diagnostic, DiagnosticKind};

/// 단계와 `sub`만 포함하는 페이지당 가이드 파일 줄 상한.
pub const MAX_PAGE_GUIDE_LINES: usize = 8;

struct Sink<'a> {
    file: &'a GuideFile,
    out: &'a mut Vec<Diagnostic>,
}

impl Sink<'_> {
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

fn describe(c: &Conditions, game: Game) -> String {
    if game == Game::Poe2 {
        return format!("league_start={}", c.league_start);
    }
    format!(
        "bandit={:?}, league_start={}, library={}",
        c.bandit, c.league_start, c.library
    )
}

fn file_name(file: &GuideFile) -> String {
    file.path.file_name().map_or_else(
        || file.path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

/// 같은 종류 표의 `(Id, en, ko)` 후보(철자 제안용).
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

fn check_step(sink: &mut Sink<'_>, base: &str, step: &Step, pack: &DataPack) {
    let names = &pack.names;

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

    if let Some(area) = &step.target_area
        && !names.areas.contains_key(area)
    {
        let hint = suggest(
            area.as_str(),
            names
                .areas
                .iter()
                .map(|(i, e)| (i.as_str(), &*e.en, &*e.ko)),
        );
        sink.push(
            &format!("{base}.target_area"),
            DiagnosticKind::UnknownId,
            format!("알 수 없는 지역 Id입니다: {area}"),
            hint,
        );
    }

    if let Some(quest) = &step.quest
        && !names.quests.contains_key(quest)
    {
        let hint = suggest(
            quest.as_str(),
            names
                .quests
                .iter()
                .map(|(i, e)| (i.as_str(), &*e.en, &*e.ko)),
        );
        sink.push(
            &format!("{base}.quest"),
            DiagnosticKind::UnknownId,
            format!("알 수 없는 퀘스트 Id입니다: {quest}"),
            hint,
        );
    }

    for (n, offer) in step.reward_offers.iter().enumerate() {
        if !pack.quest_rewards.offers.contains_key(offer) {
            let rows: Vec<(&str, &str, &str)> = pack
                .quest_rewards
                .offers
                .iter()
                .map(|(i, o): (&OfferId, _)| {
                    let (en, ko) = names
                        .quests
                        .get(&o.quest)
                        .map_or((i.as_str(), i.as_str()), |q| (&*q.en, &*q.ko));
                    (i.as_str(), en, ko)
                })
                .collect();
            let hint = suggest(offer.as_str(), rows.into_iter());
            sink.push(
                &format!("{base}.reward_offers[{n}]"),
                DiagnosticKind::UnknownId,
                format!("알 수 없는 보상 제안 Id입니다: {offer}"),
                hint,
            );
        }
    }

    for (name, value) in &step.refs {
        let path = format!("{base}.refs.{name}");
        match TypedRef::parse(value) {
            Err(e) => sink.push(
                &path,
                DiagnosticKind::KindMismatch,
                format!("참조 '{value}'를 읽을 수 없습니다: {e}"),
                Vec::new(),
            ),
            Ok(r) if !names.contains(&r) => {
                let hint = suggest(r.id(), candidates(names, &r).into_iter());
                sink.push(
                    &path,
                    DiagnosticKind::UnknownId,
                    format!("알 수 없는 {} Id입니다: {}", r.kind(), r.id()),
                    hint,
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
    for (path, text) in fields {
        match parse_template(text) {
            Err(e) => sink.push(
                &path,
                DiagnosticKind::Parse,
                format!("문장 자리표시가 올바르지 않습니다: {e}"),
                Vec::new(),
            ),
            Ok(pieces) => {
                for piece in &pieces {
                    if let Piece::Slot { name, .. } = piece
                        && !step.refs.contains_key(name)
                    {
                        sink.push(
                            &path,
                            DiagnosticKind::MissingPlaceholder,
                            format!("자리표시 {{{name}}}에 해당하는 refs가 없습니다"),
                            Vec::new(),
                        );
                    }
                }
            }
        }
    }
}

fn check_page_lengths(guide: &Guide, combos: &[Conditions], game: Game, out: &mut Vec<Diagnostic>) {
    for c in combos {
        let view = visible_steps(guide, c, None);
        let mut next = 0;
        while next < view.len() {
            let range = page(&view, next);
            next = range.end;
            let steps = &view[range];
            let lines: usize = steps.iter().map(|v| 1 + v.step.sub.len()).sum();
            if lines <= MAX_PAGE_GUIDE_LINES {
                continue;
            }

            let first = &steps[0];
            let (file, section, step) = guide
                .files
                .iter()
                .filter(|file| file.meta.act == first.act)
                .find_map(|file| {
                    file.sections
                        .iter()
                        .enumerate()
                        .filter(|(_, section)| section.id == first.section_id)
                        .find_map(|(s, section)| {
                            section
                                .steps
                                .iter()
                                .position(|step| std::ptr::eq(step, first.step))
                                .map(|t| (file, s, t))
                        })
                })
                .expect("보이는 단계는 같은 가이드의 파일에서 왔습니다");
            let act = first.act;
            let id = &first.step.id;
            let area = first
                .step
                .target_area
                .as_ref()
                .map_or("없음", |id| id.as_str());
            Sink { file, out }.push(
                &format!("section[{section}].step[{step}].id"),
                DiagnosticKind::PageTooLong,
                format!(
                    "{act}막 지역 {area}, 시작 단계 {id}: 가이드 {lines}줄 (최대 {MAX_PAGE_GUIDE_LINES}줄); {}",
                    describe(c, game)
                ),
                Vec::new(),
            );
        }
    }
}

/// 규칙 3(`EmptySection`)은 조건 조합마다가 아니라 구간마다 진단 하나를 내고,
/// 보이는 단계가 없는 조합을 메시지에 모두 적는다(컨트롤러 승인).
pub fn check(guide: &Guide, pack: &DataPack) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let pack_patch = match pack.patch() {
        Ok(p) => Some(p),
        Err(e) => {
            out.push(Diagnostic {
                file: pack.dir.join("meta.json"),
                line: 1,
                column: 1,
                severity: crate::Severity::Error,
                kind: DiagnosticKind::Parse,
                message: format!(
                    "데이터 팩 patch '{}'를 읽을 수 없습니다: {e}",
                    pack.meta.patch
                ),
                suggestions: Vec::new(),
            });
            None
        }
    };
    let game = pack.meta.game;
    let poe1;
    let poe2;
    let combos: &[Conditions] = match game {
        Game::Poe1 => {
            poe1 = all_combinations();
            &poe1
        }
        Game::Poe2 => {
            poe2 = [true, false].map(|league_start| Conditions {
                league_start,
                ..Conditions::default()
            });
            &poe2
        }
    };
    let mut acts: HashSet<u8> = HashSet::new();
    // 단계 Id -> (파일 이름, 줄)
    let mut step_ids: HashMap<&str, (String, u32)> = HashMap::new();

    for file in &guide.files {
        let mut sink = Sink {
            file,
            out: &mut out,
        };

        // 1. 요구 데이터 팩 버전
        if let Some(pack_patch) = &pack_patch {
            match PatchVersion::parse(&file.meta.datapack_min) {
                Ok(min) if min.league() > pack_patch.league() => {
                    sink.push(
                        "meta.datapack_min",
                        DiagnosticKind::Parse,
                        format!(
                            "이 가이드는 데이터 팩 {} 이상이 필요한데 현재 팩은 {}입니다",
                            file.meta.datapack_min, pack_patch
                        ),
                        Vec::new(),
                    );
                    continue;
                }
                Ok(_) => {}
                Err(e) => {
                    sink.push(
                        "meta.datapack_min",
                        DiagnosticKind::Parse,
                        format!(
                            "datapack_min '{}'을 읽을 수 없습니다: {e}",
                            file.meta.datapack_min
                        ),
                        Vec::new(),
                    );
                    continue;
                }
            }
        }

        // 2. 막 번호 중복
        if !acts.insert(file.meta.act) {
            sink.push(
                "meta.act",
                DiagnosticKind::DuplicateId,
                format!("막 번호 {}인 파일이 둘 이상입니다", file.meta.act),
                Vec::new(),
            );
        }

        // 3, 4. 조건 조합별 보이는 단계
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
            let mut empty_in: Vec<&Conditions> = Vec::new();
            let mut seen = vec![false; section.steps.len()];
            for c in combos {
                let mut any = false;
                for (t, step) in section.steps.iter().enumerate() {
                    if step.when.matches(c) {
                        any = true;
                        seen[t] = true;
                    }
                }
                if !any {
                    empty_in.push(c);
                }
            }
            if !empty_in.is_empty() {
                let message = if empty_in.len() == combos.len() {
                    format!(
                        "구간 '{}'에는 어떤 조건에서도 보이는 단계가 없습니다",
                        section.id
                    )
                } else {
                    let list: Vec<String> = empty_in.iter().map(|c| describe(c, game)).collect();
                    format!(
                        "구간 '{}'에는 보이는 단계가 없는 조건이 있습니다: {}",
                        section.id,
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
            for (t, step) in section.steps.iter().enumerate() {
                if seen[t] && !step.passing && step.target_area.is_none() {
                    sink.push(
                        &format!("{sbase}.step[{t}]"),
                        DiagnosticKind::UnknownId,
                        "target_area가 없습니다".to_owned(),
                        Vec::new(),
                    );
                }
            }
        }

        // 5, 6, 7, 8. 단계별 검사
        for (s, section) in file.sections.iter().enumerate() {
            for (t, step) in section.steps.iter().enumerate() {
                let base = format!("section[{s}].step[{t}]");
                let here = file
                    .locations
                    .get(&format!("{base}.id"))
                    .map_or(1, |l| l.line);
                match step_ids.get(step.id.as_str()) {
                    Some((first_file, first_line)) => sink.push(
                        &format!("{base}.id"),
                        DiagnosticKind::DuplicateId,
                        format!(
                            "단계 Id '{}'가 겹칩니다. 처음 위치: {first_file}:{first_line}",
                            step.id
                        ),
                        Vec::new(),
                    ),
                    None => {
                        step_ids.insert(step.id.as_str(), (file_name(file), here));
                    }
                }
                check_step(&mut sink, &base, step, pack);
            }
        }
    }

    if let Some(file) = guide.files.first() {
        let empty_in: Vec<String> = combos
            .iter()
            .filter(|c| {
                !guide
                    .files
                    .iter()
                    .flat_map(|f| &f.sections)
                    .flat_map(|s| &s.steps)
                    .any(|step| step.when.matches(c))
            })
            .map(|c| describe(c, game))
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

    check_page_lengths(guide, combos, game, &mut out);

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
