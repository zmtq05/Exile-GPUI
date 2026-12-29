use std::path::Path;

use exile_core::{
    acquire,
    datapack::{Choice, DataPack},
    game::Game,
    geometry::PhysicalRect,
    ids::{GemId, OfferId},
    input::scene::{DigitRow, DigitTarget, Digits, Scene, Surface, SurfaceId, SurfaceKind},
    pob,
    search_strings::{Entry, EntryBody, MAX_STRING_CHARS, NumberRange},
    state::{GemChoice, SlotState},
};

use super::{Trace, export};

fn wheel(name: &'static str, kind: &str, directions: &[bool]) -> Trace {
    let body = match kind {
        "template" => EntryBody::Template {
            template: "level {n}".into(),
            n: NumberRange {
                start: 6,
                min: 5,
                max: 7,
            },
        },
        "strings" => EntryBody::Strings(vec![
            "가".repeat(MAX_STRING_CHARS),
            "나".repeat(MAX_STRING_CHARS + 1),
            "last".into(),
        ]),
        "vendor" => EntryBody::Strings(vec!["first".into(), "last".into()]),
        _ => unreachable!(),
    };
    let entry = Entry {
        name: kind.into(),
        body,
        when: Vec::new(),
    };
    let mut trace = Trace::new(name);
    let mut cursor = entry.first();
    trace.step(
        "Pick",
        kind,
        (cursor.index, cursor.n, entry.render(cursor).is_ok()),
    );
    for &up in directions {
        let next = entry.wheel(cursor, up);
        cursor = next.unwrap_or_else(|| entry.far_end(up));
        let text = entry.render(cursor);
        if let Err(error) = text.as_ref() {
            assert_eq!(error.chars, MAX_STRING_CHARS + 1);
        }
        if kind == "template" {
            assert_eq!(text.as_deref(), Ok(format!("level {}", cursor.n).as_str()));
        }
        trace.step(
            "Wheel",
            up,
            (next.is_some(), cursor.index, cursor.n, text.is_ok()),
        );
    }
    trace
}

fn digits(scene: &Scene) -> (u64, bool, bool) {
    let owner = match scene.digit(1, false, || None) {
        Some(DigitTarget::Purchase(id)) => id,
        None => 0,
        _ => panic!("unexpected digit owner"),
    };
    (
        owner,
        scene.digit(2, false, || None).is_some(),
        scene.digit(1, true, || None).is_some(),
    )
}

fn popup(name: &'static str, retry: bool) -> Trace {
    let mut trace = wheel(name, "vendor", &[]);
    let hidden = Scene::default();
    if retry {
        trace.step("ShowPopup", false, digits(&hidden));
    }
    trace.step("ShowPopup", true, digits(&hidden));
    let mut acquire = Surface::new(
        SurfaceId {
            kind: SurfaceKind::Acquire,
            opening: 1,
        },
        PhysicalRect {
            x: 0,
            y: 0,
            width: 16,
            height: 16,
        },
        1,
        true,
    );
    acquire.digits = Some(Digits {
        keys: DigitRow::first(1),
        target: DigitTarget::Purchase(1),
        needs_cursor: false,
    });
    let visible = Scene::new(vec![acquire]);
    trace.step("GrantDigits", 1, digits(&visible));
    trace.step("BeginHide", "close", digits(&hidden));
    trace
}

#[derive(Clone, Copy)]
enum GemState {
    Wanted,
    Skipped,
    Acquired,
}

fn reward(name: &'static str, states: [GemState; 2], owner: Option<usize>) -> Trace {
    let mut pack = DataPack::load(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/datapack-mini"),
        Game::Poe1,
    )
    .unwrap();
    let pob = pob::parse(include_str!("../fixtures/pob/fixed_build.xml"), &pack).unwrap();
    let mut slot = SlotState {
        skill_set_selection: vec![false; pob.skill_sets.len()],
        ..Default::default()
    };
    slot.skill_set_selection[0] = true;
    let gems = [
        GemId::from("Metadata/Items/Gems/SkillGemFlameDash"),
        GemId::from("Metadata/Items/Gems/SkillGemFlameWall"),
    ];
    let id = OfferId::from("a1q2");
    pack.vendor = None;
    pack.quest_rewards.offers.retain(|key, _| key == &id);
    pack.quest_rewards.offers.get_mut(&id).unwrap().choices = gems
        .iter()
        .map(|gem| Choice {
            gem: gem.clone(),
            classes: vec![],
        })
        .collect();
    for (gem, state) in gems.iter().zip(states) {
        match state {
            GemState::Wanted => {}
            GemState::Skipped => {
                slot.gem_choices.insert(gem.clone(), GemChoice::Skip);
            }
            GemState::Acquired => slot.acquired.push(gem.clone()),
        }
    }
    if let Some(index) = owner {
        let other = GemId::from("other");
        let claimant = gems.get(index).unwrap_or(&other);
        slot.claimed_rewards.insert(claimant.clone(), id.clone());
    }
    let plan = acquire::plan(&slot, &pob, &pack);
    let mut trace = Trace::new(name);
    for (index, gem) in gems.iter().enumerate() {
        let excluded = !matches!(states[index], GemState::Wanted);
        let selected = plan.gems[gem]
            .selected
            .as_ref()
            .and_then(|c| c.reward_offer());
        let reserved = plan
            .lines_by_offer
            .get(&id)
            .into_iter()
            .flatten()
            .filter(|line| &line.gem == gem)
            .count();
        trace.step(
            "ReserveOffer",
            (owner.map_or(0, |i| i + 1), excluded, index + 1),
            (reserved, selected == Some(&id)),
        );
    }
    trace
}

#[test]
fn wheel_paste_acquire() {
    use GemState::*;
    let other = Some(2);
    export(
        "wheel-paste-acquire",
        [
            wheel("down", "template", &[false, false]),
            wheel("up", "template", &[true, true]),
            wheel("skip_and_retry", "strings", &[false, false, false]),
            wheel("wrap_back", "strings", &[true, true, true]),
            popup("cancel", false),
            popup("show_retry", true),
            reward("compete", [Wanted, Wanted], None),
            reward("skip", [Skipped, Wanted], None),
            reward("acquired", [Acquired, Wanted], None),
            reward("spent", [Wanted, Wanted], other),
            reward("spent_skip", [Skipped, Wanted], other),
            reward("owner_first", [Acquired, Skipped], Some(0)),
            reward("owner_second", [Wanted, Acquired], Some(1)),
            reward("skipped_after_reservation", [Wanted, Skipped], None),
        ],
    );
}
