use super::{Pob, notes::LEVEL_WORDS};

const MAX_TITLE_CHARS: usize = 60;

/// PoB titles that switch at a character level: `Level 30`, `lvl 12-24`, `30레벨`, `12-24`, `90+`.
pub fn title_level(title: &str) -> Option<u32> {
    if title.chars().count() > MAX_TITLE_CHARS {
        return None;
    }
    let lower = title.to_lowercase();
    for keyword in LEVEL_WORDS {
        let mut from = 0;
        while let Some(found) = lower[from..].find(keyword) {
            let start = from + found;
            let end = start + keyword.len();
            from = end;
            let before = lower[..start].chars().next_back();
            if before.is_some_and(|ch| ch.is_ascii_alphabetic()) {
                continue;
            }
            let rest = lower[end..].trim_start_matches([' ', '.', ':']);
            if let Some(level) = leading_number(rest) {
                return Some(level);
            }
            let ahead = lower[..start].trim_end();
            if let Some(level) = trailing_number(ahead) {
                return Some(level);
            }
        }
    }
    let trimmed = lower.trim_start();
    let level = leading_number(trimmed)?;
    let after = trimmed
        .trim_start_matches(|ch: char| ch.is_ascii_digit())
        .trim_start();
    (after.is_empty() || after.starts_with(['-', '~', '+', '–'])).then_some(level)
}

fn leading_number(text: &str) -> Option<u32> {
    let end = text.bytes().take_while(u8::is_ascii_digit).count();
    text[..end].parse().ok()
}

/// The number that ends `text`, or the start of a range that ends it (`12~24` → 12).
fn trailing_number(text: &str) -> Option<u32> {
    let start = text.len() - text.bytes().rev().take_while(u8::is_ascii_digit).count();
    let last = text[start..].parse().ok()?;
    let first = text[..start]
        .trim_end()
        .strip_suffix(['~', '-', '–'])
        .and_then(|range| {
            let range = range.trim_end();
            let from = range.len() - range.bytes().rev().take_while(u8::is_ascii_digit).count();
            range[from..].parse().ok()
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
