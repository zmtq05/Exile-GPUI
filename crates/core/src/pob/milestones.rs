use super::{Pob, notes::LEVEL_WORDS};

const MAX_TITLE_CHARS: usize = 60;
const LINKS: std::ops::RangeInclusive<u32> = 2..=6;
const LAST_ACT: u32 = 10;

/// PoB titles that switch at a character level: `Level 30`, `lvl 12-24`, `30레벨`, `12-24`, `90+`.
pub fn title_level(title: &str) -> Option<u32> {
    if title.chars().count() > MAX_TITLE_CHARS {
        return None;
    }
    let lower = title.trim().to_lowercase();
    for word in std::iter::once("character level").chain(LEVEL_WORDS) {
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
    let level = leading_number(&lower, false)?;
    let after = lower
        .trim_start_matches(|ch: char| ch.is_ascii_digit())
        .trim_start();
    let em_dash_range = after
        .strip_prefix('—')
        .is_some_and(|end| end.trim().parse::<u32>().is_ok());
    (after.is_empty() || after.starts_with(['-', '~', '+', '–']) || em_dash_range).then_some(level)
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
    if let Some(left) = before.strip_suffix('—') {
        let left = left.trim_start_matches(['[', '(']).trim();
        return Some(left.parse().unwrap_or(last));
    }
    let first = before.strip_suffix(['~', '-', '–']).and_then(|range| {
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

fn latest_started<'a>(titles: impl Iterator<Item = (usize, &'a str)>, level: u32) -> Option<usize> {
    titles
        .filter_map(|(index, title)| Some((title_level(title.trim())?, index)))
        .filter(|&(start, _)| start <= level)
        .max()
        .map(|(_, index)| index)
}

impl Pob {
    fn titled<'a>(
        &'a self,
        tree_selection: &'a [bool],
        skill_selection: &'a [bool],
    ) -> (
        impl Iterator<Item = (usize, &'a str)>,
        impl Iterator<Item = (usize, &'a str)>,
        impl Iterator<Item = &'a str>,
    ) {
        let trees = checked(&self.specs, tree_selection).map(|(i, spec)| (i, spec.title.trim()));
        let sets = checked(&self.skill_sets, skill_selection).map(|(i, set)| (i, set.title.trim()));
        let groups = checked(&self.skill_sets, skill_selection)
            .flat_map(|(_, set)| &set.groups)
            .filter(|group| group.enabled)
            .map(|group| group.label.trim());
        (trees, sets, groups)
    }

    /// Checked trees, skill sets and enabled socket groups whose titles start at `level`.
    pub fn level_milestones<'a>(
        &'a self,
        level: u32,
        tree_selection: &'a [bool],
        skill_selection: &'a [bool],
    ) -> LevelMilestones<'a> {
        let at = |&(_, title): &(usize, &str)| title_level(title) == Some(level);
        let (trees, sets, groups) = self.titled(tree_selection, skill_selection);
        let groups = groups
            .filter(|title| title_level(title) == Some(level))
            .fold(Vec::new(), |mut labels, label| {
                if !labels.contains(&label) {
                    labels.push(label);
                }
                labels
            });
        LevelMilestones {
            trees: trees.filter(at).collect(),
            skill_sets: sets.filter(at).collect(),
            groups,
        }
    }

    /// Document index of the checked tree in use at `level`: the latest whose title starts at or
    /// below it.
    pub fn tree_for_level(&self, level: u32, tree_selection: &[bool]) -> Option<usize> {
        latest_started(
            checked(&self.specs, tree_selection).map(|(i, spec)| (i, spec.title.as_str())),
            level,
        )
    }

    /// Document index of the checked skill set in use at `level`, like [`Self::tree_for_level`].
    pub fn skill_set_for_level(&self, level: u32, skill_selection: &[bool]) -> Option<usize> {
        latest_started(
            checked(&self.skill_sets, skill_selection).map(|(i, set)| (i, set.title.as_str())),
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
        let (trees, sets, groups) = self.titled(tree_selection, skill_selection);
        trees
            .chain(sets)
            .map(|(_, title)| title)
            .chain(groups)
            .filter_map(title_level)
            .filter(|&start| start > level)
            .min()
    }
}
