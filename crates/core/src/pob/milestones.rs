use super::{Pob, notes::LEVEL_WORDS};

const MAX_TITLE_CHARS: usize = 60;

/// PoB titles that switch at a character level: `Level 30`, `lvl 12-24`, `30레벨`, `12-24`, `90+`.
pub fn title_level(title: &str) -> Option<u32> {
    if title.chars().count() > MAX_TITLE_CHARS {
        return None;
    }
    let lower = title.trim().to_lowercase();
    // Separate markers keep their established priority (e.g. a gem Lv.1
    // and a character Level 38). Only a range joins the two numbers.
    for word in LEVEL_WORDS {
        for (start, _) in lower.match_indices(word) {
            let before = &lower[..start];
            let rest = &lower[start + word.len()..];
            if before.ends_with(|ch: char| ch.is_ascii_alphabetic())
                || (word.is_ascii() && rest.starts_with(|ch: char| ch.is_ascii_alphabetic()))
            {
                continue;
            }
            // In "12레벨 4링크" the adjacent number is the level, not the socket count.
            if matches!(word, "레벨" | "렙")
                && let Some(level) = trailing_number(before)
            {
                return Some(level);
            }
            if let Some(level) = leading_number(rest.trim_start_matches([' ', '.', ':'])) {
                return Some(marked_range_start(before).unwrap_or(level));
            }
            if let Some(level) = trailing_number(before.trim_end()) {
                return Some(level);
            }
        }
    }
    let level = leading_number(&lower)?;
    let after = lower
        .trim_start_matches(|ch: char| ch.is_ascii_digit())
        .trim_start();
    // Without a level marker, require the entire range: not "4 — 6 Links".
    let em_dash_range = after
        .strip_prefix('—')
        .is_some_and(|end| end.trim().parse::<u32>().is_ok());
    (after.is_empty() || after.starts_with(['-', '~', '+', '–']) || em_dash_range).then_some(level)
}

fn leading_number(text: &str) -> Option<u32> {
    let end = text.bytes().take_while(u8::is_ascii_digit).count();
    text[..end].parse().ok()
}

fn split_trailing_number(text: &str) -> Option<(&str, u32)> {
    let prefix = text.trim_end_matches(|ch: char| ch.is_ascii_digit());
    Some((prefix.trim_end(), text[prefix.len()..].parse().ok()?))
}

/// Left endpoint of "Lv.12 - Level 24" or "12렙 ~ 24레벨", given
/// the text immediately before the second endpoint.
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

/// The number that ends `text`, or the start of a range that ends it (`12~24` → 12).
fn trailing_number(text: &str) -> Option<u32> {
    let (before, last) = split_trailing_number(text)?;
    if let Some(first) = marked_range_start(before) {
        return Some(first);
    }
    // An em dash can also separate a label or game version from a level.
    // Only a leading number, as in "[12—24레벨]", starts a range here.
    if let Some(left) = before.strip_suffix('—') {
        let left = left.trim_start_matches(['[', '(']).trim();
        return Some(left.parse().unwrap_or(last));
    }
    let first = before.strip_suffix(['~', '-', '–']).and_then(|range| {
        let (prefix, first) = split_trailing_number(range.trim_end())?;
        // "Act 3 - 12레벨" is not a level range starting at 3.
        if matches!(
            prefix.split_whitespace().next_back(),
            Some("act" | "acts" | "액트")
        ) {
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

/// Entries the user checked. A selection that does not match the PoB (an older save) counts every
/// entry as checked.
fn checked<'a, T>(items: &'a [T], selection: &'a [bool]) -> impl Iterator<Item = (usize, &'a T)> {
    let all = selection.len() != items.len();
    items
        .iter()
        .enumerate()
        .filter(move |&(index, _)| all || selection[index])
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
