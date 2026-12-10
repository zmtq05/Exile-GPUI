use super::Pob;

const MAX_TITLE_CHARS: usize = 60;

/// PoB titles that switch at a character level: `Level 30`, `lvl 12-24`, `30레벨`, `12-24`, `90+`.
pub fn title_level(title: &str) -> Option<u32> {
    if title.chars().count() > MAX_TITLE_CHARS {
        return None;
    }
    let lower = title.to_lowercase();
    for keyword in ["levels", "level", "lvls", "lvl", "lv", "레벨"] {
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

fn trailing_number(text: &str) -> Option<u32> {
    let start = text.len() - text.bytes().rev().take_while(u8::is_ascii_digit).count();
    text[start..].parse().ok()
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

impl Pob {
    /// Checked trees, skill sets and socket groups whose titles start at `level`. A selection that does not match
    /// the PoB (an older save) counts every entry as checked.
    pub fn level_milestones(
        &self,
        level: u32,
        tree_selection: &[bool],
        skill_selection: &[bool],
    ) -> LevelMilestones<'_> {
        fn pick<'a, T>(
            items: &'a [T],
            selection: &[bool],
            title: fn(&T) -> &str,
            level: u32,
        ) -> Vec<(usize, &'a str)> {
            let all = selection.len() != items.len();
            items
                .iter()
                .zip(selection.iter().copied().chain(std::iter::repeat(true)))
                .enumerate()
                .filter(|&(_, (item, checked))| {
                    (all || checked) && title_level(title(item)) == Some(level)
                })
                .map(|(index, (item, _))| (index, title(item).trim()))
                .collect()
        }
        let all_sets = skill_selection.len() != self.skill_sets.len();
        let groups = self
            .skill_sets
            .iter()
            .enumerate()
            .filter(|&(index, _)| all_sets || skill_selection[index])
            .flat_map(|(_, set)| &set.groups)
            .filter(|group| group.enabled && title_level(&group.label) == Some(level))
            .map(|group| group.label.trim())
            .fold(Vec::new(), |mut labels, label| {
                if !labels.contains(&label) {
                    labels.push(label);
                }
                labels
            });
        LevelMilestones {
            trees: pick(&self.specs, tree_selection, |spec| &spec.title, level),
            skill_sets: pick(&self.skill_sets, skill_selection, |set| &set.title, level),
            groups,
        }
    }
}
