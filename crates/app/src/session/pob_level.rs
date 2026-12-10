use exile_core::{datapack::DataPack, pob::notes::notes_from_raw};

use crate::slots::RuntimeSlot;

use super::{NoticeLevel, Session, UiNotice};

/// Usable gems named in one level-up toast; the rest are counted.
const MAX_USABLE_GEMS: usize = 4;

/// Names the PoB trees, skill sets and note heading that start at `level` and the acquired gems
/// that become usable at it, and moves the tree view forward to the first such tree.
pub(super) fn pob_level_up(
    runtime: &mut RuntimeSlot,
    pack: &DataPack,
    level: u32,
) -> Option<UiNotice> {
    let state = &runtime.state;
    let milestones = runtime.pob.as_ref()?.level_milestones(
        level,
        &state.tree_selection,
        &state.skill_set_selection,
    );
    let note = state
        .pob
        .as_ref()
        .and_then(|pob| notes_from_raw(&pob.raw)?.level_heading(level));
    let stage = milestones
        .trees
        .first()
        .and_then(|&(index, _)| u32::try_from(index).ok())
        .filter(|&stage| stage > state.tree_stage);
    let mut usable: Vec<String> = state
        .acquired
        .iter()
        .filter(|gem| {
            pack.gems
                .get(*gem)
                .is_some_and(|entry| entry.required_level == level)
        })
        .filter_map(|gem| pack.names.gems.get(gem).map(|name| name.ko.clone()))
        .collect();
    let more_usable = usable.len().saturating_sub(MAX_USABLE_GEMS);
    usable.truncate(MAX_USABLE_GEMS);
    let switch = !milestones.is_empty() || note.is_some();
    let titles = |entries: Vec<(usize, &str)>| -> Vec<String> {
        entries
            .into_iter()
            .map(|(_, title)| title.to_owned())
            .collect()
    };
    let mut parts: Vec<String> = [
        ("트리", titles(milestones.trees)),
        ("스킬\u{a0}세트", titles(milestones.skill_sets)),
        (
            "묶음",
            milestones.groups.into_iter().map(str::to_owned).collect(),
        ),
        ("노트", note.into_iter().collect()),
        ("쓸\u{a0}수\u{a0}있는\u{a0}젬", usable),
    ]
    .into_iter()
    .filter(|(_, titles)| !titles.is_empty())
    .map(|(label, titles)| {
        // Each item stays on one line; the toast wraps only between items.
        let quoted: Vec<String> = titles
            .iter()
            .map(|title| format!("「{}」", title.replace(' ', "\u{a0}")))
            .collect();
        format!("{label}\u{a0}{}", quoted.join(", "))
    })
    .collect();
    if more_usable > 0
        && let Some(gems) = parts.last_mut()
    {
        // The usable gems come last, so the count closes their list.
        gems.push_str(&format!(" 외\u{a0}{more_usable}개"));
    }
    if let Some(stage) = stage
        && runtime.writable
    {
        runtime.state.tree_stage = stage;
        runtime.dirty = true;
    }
    (!parts.is_empty()).then(|| {
        let what = if switch {
            "PoB 전환"
        } else {
            "젬 사용 가능"
        };
        UiNotice::new(
            "pob-level",
            format!("레벨 {level} · {what}"),
            NoticeLevel::Info,
        )
        .with_detail(parts.join(" · "))
    })
}

impl Session {
    /// The next level at which a checked PoB tree, skill set or socket group starts.
    pub fn next_pob_milestone(&self) -> Option<u32> {
        let state = self.active_state();
        self.active_pob()?.next_milestone_level(
            state.last_level?,
            &state.tree_selection,
            &state.skill_set_selection,
        )
    }
}
