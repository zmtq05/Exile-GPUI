use exile_core::{datapack::DataPack, pob::notes::notes_from_raw};

use crate::slots::RuntimeSlot;

use super::{NoticeLevel, Session, UiNotice};

const MAX_USABLE_GEMS: usize = 4;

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
    // 제목이 없으면 설정 창의 목록과 같은 이름으로 알린다.
    let titles = |kind: &str, entries: Vec<(usize, &str)>| -> Vec<String> {
        entries
            .into_iter()
            .map(|(index, title)| match title {
                "" => format!("{kind} {}", index + 1),
                title => title.to_owned(),
            })
            .collect()
    };
    let mut parts: Vec<String> = [
        ("트리", titles("트리", milestones.trees)),
        ("스킬\u{a0}세트", titles("스킬 세트", milestones.skill_sets)),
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
            format!("Lv.{level}: {what}"),
            NoticeLevel::Info,
        )
        .with_detail(parts.join(" | "))
    })
}

impl Session {
    /// The next level at which a checked PoB tree or skill set (or, in PoE2, a socket group) starts.
    pub fn next_pob_milestone(&self) -> Option<u32> {
        let state = self.active_state();
        self.active_pob()?.next_milestone_level(
            state.last_level?,
            &state.tree_selection,
            &state.skill_set_selection,
        )
    }
}
