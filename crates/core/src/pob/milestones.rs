use std::collections::BTreeSet;

use super::{LoadoutTitle, Pob, SkillSet, TreeSpec, notes::LEVEL_WORDS};
use crate::datapack::DataPack;
use crate::game::Game;
use crate::guide::Bandit;
use crate::tree::{points::finish_level, version::resolve};

const MAX_TITLE_CHARS: usize = 60;
const LINKS: std::ops::RangeInclusive<u32> = 2..=6;
const LAST_ACT: u32 = 10;

/// PoE2 titles that switch at a character level: `Level 30`, `lvl 12-24`, `30레벨`, `12-24`, `90+`.
/// PoE1 uses tree points instead ([`schedule_trees`]).
fn title_level(title: &str) -> Option<u32> {
    if title.chars().count() > MAX_TITLE_CHARS {
        return None;
    }
    let lower = title
        .trim()
        .to_lowercase()
        .replace(char::is_whitespace, " ");
    level_candidate(&lower).filter(|level| (1..=100).contains(level))
}

fn level_candidate(lower: &str) -> Option<u32> {
    // `젬 레벨 1 - 캐릭터 레벨 38`의 대시는 레벨 범위를 잇지 않는다.
    for marker in ["character ", "캐릭터"] {
        for (start, _) in lower.match_indices(marker) {
            if lower[..start].ends_with(|ch: char| ch.is_ascii_alphabetic()) {
                continue;
            }
            let label = lower[start + marker.len()..].trim_start();
            if let Some(rest) = LEVEL_WORDS
                .into_iter()
                .find_map(|word| label.strip_prefix(word))
                && !rest.starts_with(|ch: char| ch.is_ascii_alphabetic())
            {
                if let Some(level) = leading_number(rest.trim_start_matches([' ', '.', ':']), true)
                {
                    return Some(level);
                }
                let before = lower[..start].trim_end();
                if let Some((prefix, level)) = split_trailing_number(before) {
                    // 앞에 레벨 단위가 따로 있으면 'Gem Level 1 - 38 Character Level'처럼 구분한 것이다.
                    if marked_range_start(prefix).is_some() {
                        return Some(level);
                    }
                    return trailing_number(before);
                }
            }
            let unit = label.trim_start_matches(|ch: char| {
                ch.is_ascii_digit() || matches!(ch, ' ' | '-' | '~' | '–' | '—')
            });
            if (unit.starts_with("레벨") || unit.starts_with('렙'))
                && let Some((level, _)) = split_leading_number(label)
            {
                return Some(level);
            }
        }
    }
    for word in LEVEL_WORDS {
        for (start, _) in lower.match_indices(word) {
            let before = &lower[..start];
            let rest = &lower[start + word.len()..];
            if before.ends_with(|ch: char| ch.is_ascii_alphabetic())
                || (word.is_ascii() && rest.starts_with(|ch: char| ch.is_ascii_alphabetic()))
            {
                continue;
            }
            if matches!(word, "레벨" | "렙")
                && let Some(level) = trailing_number(before)
            {
                return Some(level);
            }
            if let Some(level) = leading_number(rest.trim_start_matches([' ', '.', ':']), true) {
                return Some(marked_range_start(before).unwrap_or(level));
            }
            if let Some(level) = trailing_number(before.trim_end()) {
                return Some(level);
            }
        }
    }
    let level = leading_number(lower, false)?;
    let after = lower
        .trim_start_matches(|ch: char| ch.is_ascii_digit())
        .trim_start();
    let em_dash_range = after
        .strip_prefix('—')
        .is_some_and(|end| end.trim().parse::<u32>().is_ok());
    let numeric_range = after
        .strip_prefix(['-', '–'])
        .and_then(|end| split_leading_number(end.trim_start()))
        .is_some();
    // 한 자리 번호는 `3 - Endgame`처럼 단계 순서일 수 있다.
    let named_level = level >= 10
        && after.strip_prefix(['-', '–', '—']).is_some_and(|name| {
            let name = name.trim_start();
            let label = name
                .strip_prefix('[')
                .and_then(|s| s.split_once(']'))
                .or_else(|| name.strip_prefix('(').and_then(|s| s.split_once(')')))
                .map_or(name, |(label, _)| label.trim_start());
            label.starts_with(char::is_alphabetic)
        });
    (after.is_empty()
        || after.starts_with(['~', '+'])
        || numeric_range
        || em_dash_range
        || named_level)
        .then_some(level)
}

/// `after_level_word`이면 `4 - 4-Link`의 띄어 쓴 대시를 범위가 아니라 구분자로 본다.
fn leading_number(text: &str, after_level_word: bool) -> Option<u32> {
    let (number, rest) = split_leading_number(text)?;
    // `4-Link`, `4-6 Links`, `4링크`의 숫자는 레벨이 아니라 링크 수다.
    let range_end = || {
        let trimmed = rest.trim_start();
        let dash = if after_level_word { rest } else { trimmed };
        let end = trimmed
            .strip_prefix('~')
            .or_else(|| dash.strip_prefix(['-', '–', '—']))?;
        let (end, unit) = split_leading_number(end.trim_start())?;
        LINKS.contains(&end).then_some(unit)
    };
    let unit = range_end().unwrap_or(rest).trim_start();
    let unit = unit.strip_prefix('-').unwrap_or(unit);
    let links = LINKS.contains(&number) && (unit.starts_with("link") || unit.starts_with("링크"));
    (!links).then_some(number)
}

fn split_leading_number(text: &str) -> Option<(u32, &str)> {
    let end = text.bytes().take_while(u8::is_ascii_digit).count();
    Some((text[..end].parse().ok()?, &text[end..]))
}

fn split_trailing_number(text: &str) -> Option<(&str, u32)> {
    let prefix = text.trim_end_matches(|ch: char| ch.is_ascii_digit());
    Some((prefix, text[prefix.len()..].parse().ok()?))
}

fn marked_range_start(before: &str) -> Option<u32> {
    let left = before
        .trim_end()
        .strip_suffix(['~', '-', '–', '—'])?
        .trim_end();
    LEVEL_WORDS.into_iter().find_map(|word| {
        let (prefix, suffix) = left.rsplit_once(word)?;
        if prefix.ends_with(|ch: char| ch.is_ascii_alphabetic()) {
            return None;
        }
        if suffix.is_empty() {
            return split_trailing_number(prefix.trim_end()).map(|(_, level)| level);
        }
        suffix.trim_start_matches([' ', '.', ':']).parse().ok()
    })
}

fn trailing_number(text: &str) -> Option<u32> {
    let (before, last) = split_trailing_number(text)?;
    let before = before.trim_end();
    if let Some(first) = marked_range_start(before) {
        return Some(first);
    }
    let first = before.strip_suffix(['~', '-', '–', '—']).and_then(|range| {
        let (prefix, first) = split_trailing_number(range.trim_end())?;
        // `Act 3`, `Act-3`은 막 번호지만 `액트 (8-12레벨)`, `액트 - 8-12레벨`의 8은 레벨이다.
        let label = prefix.strip_suffix('-').unwrap_or(prefix);
        let label = label
            .trim_end_matches(|ch: char| ch.is_whitespace() || matches!(ch, '.' | ':' | '#'))
            .rsplit(|ch: char| !ch.is_alphanumeric())
            .next();
        if (first <= LAST_ACT && matches!(label, Some("act" | "acts" | "액트")))
            || matches!(prefix.as_bytes(), [.., b'0'..=b'9', b'.'])
        {
            return None;
        }
        Some(first)
    });
    Some(first.unwrap_or(last))
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct LevelMilestones<'a> {
    /// Document index and title of each tree spec.
    pub trees: Vec<(usize, &'a str)>,
    pub skill_sets: Vec<(usize, &'a str)>,
    /// Enabled socket-group labels in checked skill sets.
    pub groups: Vec<&'a str>,
}

impl LevelMilestones<'_> {
    pub fn is_empty(&self) -> bool {
        self.trees.is_empty() && self.skill_sets.is_empty() && self.groups.is_empty()
    }
}

fn checked<'a, T>(items: &'a [T], selection: &'a [bool]) -> impl Iterator<Item = (usize, &'a T)> {
    let select_all_on_length_mismatch = selection.len() != items.len();
    items
        .iter()
        .enumerate()
        .filter(move |&(index, _)| select_all_on_length_mismatch || selection[index])
}

fn latest_started(starts: impl Iterator<Item = (usize, Option<u32>)>, level: u32) -> Option<usize> {
    starts
        .filter_map(|(index, start)| Some((start?, index)))
        .filter(|&(start, _)| start <= level)
        .max()
        .map(|(_, index)| index)
}

/// 문서 순서로 앞 트리를 다 찍은 레벨에 다음 트리를 시작한다.
pub(super) fn schedule_trees(specs: &mut [TreeSpec], bandit: Bandit, pack: &DataPack) {
    // PoB의 `None`은 도적을 모두 처치한 선택이며 점수를 1점 더 준다.
    let bandit_points = u32::from(bandit == Bandit::None);
    let mut reached = 1;
    // 같은 자료를 쓰는 여러 단계는 이번 가져오기에서 한 번만 읽고, 실패하면 다음에 다시 읽는다.
    let mut unreadable = BTreeSet::new();
    for spec in specs {
        let Ok(tree) = resolve(&spec.tree_version, pack) else {
            continue;
        };
        if unreadable.contains(&tree.version) {
            continue;
        }
        let Some(free) = pack.free_nodes(&tree) else {
            unreadable.insert(tree.version);
            continue;
        };
        let points = spec.nodes.difference(free).count() as u32;
        let finish = finish_level(points, bandit_points);
        if finish > reached {
            spec.start_level = Some(reached);
            reached = finish;
        }
    }
}

/// PoB 로드아웃처럼 같은 `{식별자}`를 쓰거나, 식별자 없이 제목이 같으면 짝이다.
fn same_loadout(tree: &LoadoutTitle, set: &LoadoutTitle) -> bool {
    match (&tree.ids, &set.ids) {
        (Some(tree), Some(set)) => !tree.is_disjoint(set),
        (None, None) => loadout_name(tree) == loadout_name(set),
        (Some(_), None) | (None, Some(_)) => false,
    }
}

pub(super) fn parse_loadout_ids(title: &str) -> Option<BTreeSet<Box<str>>> {
    let (ids, _) = title.split_once('{')?.1.split_once('}')?;
    if ids.is_empty()
        || !ids
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b',')
    {
        return None;
    }
    // PoB의 `[^%,]+` 규칙처럼 빈 항목은 건너뛰고 유효한 ID만 모은다.
    Some(
        ids.split(',')
            .filter(|id| !id.is_empty())
            .map(Box::from)
            .collect(),
    )
}

fn loadout_name(title: &str) -> &str {
    match title.trim() {
        "" => "Default",
        name => name,
    }
}

impl Pob {
    /// 스킬 세트를 쓰기 시작하는 레벨. PoE1은 짝인 트리마다 하나씩, PoE2는 제목에서 읽는다.
    fn skill_set_starts(&self, set: &SkillSet) -> impl Iterator<Item = u32> {
        self.skill_set_starts_through(set, u32::MAX)
    }

    fn skill_set_starts_through(&self, set: &SkillSet, level: u32) -> impl Iterator<Item = u32> {
        let (specs, title) = match self.game {
            Game::Poe1 => (self.specs.as_slice(), None),
            Game::Poe2 => (&[][..], title_level(set.title.trim())),
        };
        specs
            .iter()
            .filter_map(move |spec| {
                let start = spec.start_level?;
                (start <= level && same_loadout(&spec.title, &set.title)).then_some(start)
            })
            .chain(title.filter(|&start| start <= level))
    }

    /// 같은 세트를 나중에 다시 쓰더라도 설정에는 첫 시작 레벨을 표시한다.
    pub fn skill_set_start_level(&self, set: &SkillSet) -> Option<u32> {
        self.skill_set_starts(set).min()
    }

    /// 마지막으로 도달한 시작 레벨. 아직 쓰지 않는 세트는 미리 연 탭을 유지하도록 첫 시작을 돌려준다.
    pub fn skill_set_start_at(&self, set: &SkillSet, level: u32) -> Option<u32> {
        self.skill_set_starts(set)
            .min_by_key(|&start| (start > level, start.abs_diff(level)))
    }

    /// Enabled socket-group labels in checked skill sets, with the level each names. PoE1 has no
    /// tree to pair a group with.
    fn group_starts<'a>(&'a self, selection: &'a [bool]) -> impl Iterator<Item = (u32, &'a str)> {
        checked(&self.skill_sets, selection)
            .filter(|_| self.game == Game::Poe2)
            .flat_map(|(_, set)| &set.groups)
            .filter(|group| group.enabled)
            .filter_map(|group| {
                let label = group.label.trim();
                Some((title_level(label)?, label))
            })
    }

    /// Checked trees, skill sets and enabled socket groups that start at `level`.
    pub fn level_milestones<'a>(
        &'a self,
        level: u32,
        tree_selection: &'a [bool],
        skill_selection: &'a [bool],
    ) -> LevelMilestones<'a> {
        let mut milestones = LevelMilestones {
            trees: checked(&self.specs, tree_selection)
                .filter(|(_, spec)| spec.start_level == Some(level))
                .map(|(index, spec)| (index, spec.title.trim()))
                .collect(),
            ..LevelMilestones::default()
        };
        let mut sets = checked(&self.skill_sets, skill_selection).peekable();
        if sets.peek().is_none() {
            return milestones;
        }
        if self.game == Game::Poe1 {
            // 선택하지 않은 트리도 스킬 세트의 시작 레벨을 정한다.
            let titles: Vec<_> = self
                .specs
                .iter()
                .filter(|spec| spec.start_level == Some(level))
                .map(|spec| &spec.title)
                .collect();
            if !titles.is_empty() {
                milestones.skill_sets = sets
                    .filter(|(_, set)| titles.iter().any(|title| same_loadout(title, &set.title)))
                    .map(|(index, set)| (index, set.title.trim()))
                    .collect();
            }
        } else {
            milestones.skill_sets = sets
                .filter(|(_, set)| self.skill_set_starts(set).any(|start| start == level))
                .map(|(index, set)| (index, set.title.trim()))
                .collect();
            for (start, label) in self.group_starts(skill_selection) {
                if start == level && !milestones.groups.contains(&label) {
                    milestones.groups.push(label);
                }
            }
        }
        milestones
    }

    /// Document index of the checked tree in use at `level`: the latest that starts at or below it.
    pub fn tree_for_level(&self, level: u32, tree_selection: &[bool]) -> Option<usize> {
        latest_started(
            checked(&self.specs, tree_selection).map(|(index, spec)| (index, spec.start_level)),
            level,
        )
    }

    /// Document index of the checked skill set in use at `level`, like [`Self::tree_for_level`].
    pub fn skill_set_for_level(&self, level: u32, skill_selection: &[bool]) -> Option<usize> {
        if skill_selection.len() == self.skill_sets.len() && !skill_selection.contains(&true) {
            return None;
        }
        latest_started(
            checked(&self.skill_sets, skill_selection)
                .map(|(index, set)| (index, self.skill_set_starts_through(set, level).max())),
            level,
        )
    }

    /// The lowest milestone level above `level`.
    pub fn next_milestone_level(
        &self,
        level: u32,
        tree_selection: &[bool],
        skill_selection: &[bool],
    ) -> Option<u32> {
        let trees = checked(&self.specs, tree_selection).filter_map(|(_, spec)| spec.start_level);
        if self.game == Game::Poe1 {
            // 스킬 세트의 시작 레벨은 짝인 트리에서만 온다. 가장 이른 트리를
            // 이미 선택했으면 스킬 세트를 대조해도 그보다 앞당길 수 없다.
            let mut next = trees.filter(|&start| start > level).min();
            let earliest = self
                .specs
                .iter()
                .filter_map(|spec| spec.start_level)
                .filter(|&start| start > level)
                .min();
            for (_, set) in checked(&self.skill_sets, skill_selection) {
                if next == earliest {
                    break;
                }
                for spec in &self.specs {
                    if let Some(start) = spec.start_level
                        && start > level
                        && next.is_none_or(|known| start < known)
                        && same_loadout(&spec.title, &set.title)
                    {
                        next = Some(start);
                    }
                }
            }
            return next;
        }
        trees
            .chain(
                checked(&self.skill_sets, skill_selection)
                    .flat_map(|(_, set)| self.skill_set_starts(set)),
            )
            .chain(self.group_starts(skill_selection).map(|(start, _)| start))
            .filter(|&start| start > level)
            .min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_loadout_titles_match_by_id_after_import_and_replacement() {
        let dir =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/datapack-mini");
        let pack = DataPack::load(&dir, Game::Poe1).unwrap();
        let xml = format!(
            r#"<PathOfBuilding><Build className="Witch"/>
            <Tree><Spec classId="3" ascendClassId="0" title="Tree {{2}}"/></Tree>
            <Skills><SkillSet id="1" title="{} {{2,3}}"/></Skills></PathOfBuilding>"#,
            "스킬".repeat(1024)
        );
        let mut pob = crate::pob::parse(&xml, &pack).unwrap();
        let tree = &pob.specs[0].title;
        let set = &mut pob.skill_sets[0].title;
        assert!(same_loadout(tree, set));
        *set = "Links {3}".into();
        assert!(!same_loadout(tree, set));
    }
}
