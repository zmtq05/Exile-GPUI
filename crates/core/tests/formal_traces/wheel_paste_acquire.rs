use std::path::Path;

use exile_core::{
    acquire,
    datapack::{Choice, DataPack},
    game::Game,
    geometry::PhysicalRect,
    ids::{GemId, OfferId},
    input::scene::{DigitRow, DigitTarget, Digits, Scene, Surface, SurfaceId, SurfaceKind},
    pob,
    search_strings::{Cursor, Entry, EntryBody, MAX_STRING_CHARS, NumberRange},
    state::{GemChoice, SlotState},
};

use super::{Trace, export};

fn wheel(name: &'static str, kind: &str, directions: &[bool]) -> Trace {
    let body = match kind {
        "template" | "lower" | "upper" => {
            let min = match kind {
                "lower" => i32::MIN,
                "upper" => i32::MAX - 2,
                _ => 5,
            };
            EntryBody::Template {
                template: "level {n}".into(),
                n: NumberRange {
                    start: min + 1,
                    min,
                    max: min + 2,
                },
            }
        }
        "strings" => EntryBody::Strings(vec![
            "가".repeat(MAX_STRING_CHARS),
            "나".repeat(MAX_STRING_CHARS + 1),
            "last".into(),
        ]),
        "sparse" => EntryBody::Strings(vec![
            "   ".into(),
            "가".repeat(MAX_STRING_CHARS),
            "\t".into(),
            "나".repeat(MAX_STRING_CHARS + 1),
            "".into(),
            "\u{3000}".into(),
            " last ".into(),
            " ".into(),
        ]),
        "vendor" => EntryBody::Strings(vec!["first".into(), "last".into()]),
        _ => unreachable!(),
    };
    let entry = Entry {
        name: kind.into(),
        body,
        when: Vec::new(),
    };
    let view = |c: Cursor| {
        let label = entry.position_label(c);
        let position = match entry.body {
            EntryBody::Template { .. } => label.strip_prefix("숫자 ").unwrap(),
            EntryBody::Strings(_) => &label,
        };
        (c.index, c.n.to_string(), position.to_owned())
    };
    assert!(entry.enabled() && entry.scrollable());
    let mut trace = Trace::new(name);
    let mut cursor = entry.first();
    trace.step("Pick", kind, (view(cursor), entry.render(cursor).is_ok()));
    for &up in directions {
        let next = entry.wheel(cursor, up);
        cursor = next.unwrap_or_else(|| entry.far_end(up));
        let text = entry.render(cursor);
        if let Err(error) = text.as_ref() {
            assert_eq!(error.chars, MAX_STRING_CHARS + 1);
        }
        if matches!(entry.body, EntryBody::Template { .. }) {
            assert_eq!(text.as_deref(), Ok(format!("level {}", cursor.n).as_str()));
        }
        trace.step("Wheel", up, (next.is_some(), view(cursor), text.is_ok()));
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

struct RewardFixture {
    pack: DataPack,
    pob: pob::Pob,
    gems: [GemId; 2],
    id: OfferId,
}

impl RewardFixture {
    fn new() -> Self {
        let mut pack = DataPack::load(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/datapack-mini"),
            Game::Poe1,
        )
        .unwrap();
        let pob = pob::parse(include_str!("../fixtures/pob/fixed_build.xml"), &pack).unwrap();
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

        Self {
            pack,
            pob,
            gems,
            id,
        }
    }

    fn reward(&self, name: String, states: [GemState; 2], owner: Option<usize>) -> Trace {
        let Self {
            pack,
            pob,
            gems,
            id,
        } = self;
        let mut slot = SlotState {
            skill_set_selection: vec![false; pob.skill_sets.len()],
            ..Default::default()
        };
        slot.skill_set_selection[0] = true;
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
        let plan = acquire::plan(&slot, pob, pack);
        let mut trace = Trace::new(name);
        for (index, gem) in gems.iter().enumerate() {
            let excluded = !matches!(states[index], GemState::Wanted);
            let selected = plan.gems[gem]
                .selected
                .as_ref()
                .and_then(|c| c.reward_offer());
            let reserved = plan
                .lines_by_offer
                .get(id)
                .into_iter()
                .flatten()
                .filter(|line| &line.gem == gem)
                .count();
            trace.step(
                "ReserveOffer",
                (owner.map_or(0, |i| i + 1), excluded, index + 1),
                (reserved, selected == Some(id)),
            );
        }
        trace
    }
}

#[test]
fn wheel_paste_acquire() {
    use GemState::*;
    let mut cases = vec![
        wheel("down", "template", &[false, false]),
        wheel("up", "template", &[true, true]),
        wheel("min_wrap", "lower", &[false, false]),
        wheel("max_wrap", "upper", &[true, true]),
        wheel("skip_and_retry", "strings", &[false, false, false]),
        wheel("wrap_back", "strings", &[true, true, true]),
        wheel("sparse_down", "sparse", &[false, false, false]),
        wheel("sparse_up", "sparse", &[true, true, true]),
        popup("cancel", false),
        popup("show_retry", true),
    ];
    let fixture = RewardFixture::new();
    let states = [
        (Wanted, "wanted"),
        (Skipped, "skipped"),
        (Acquired, "acquired"),
    ];
    let owners = [
        (None, "free"),
        (Some(0), "first"),
        (Some(1), "second"),
        (Some(2), "other"),
    ];
    for (a, left) in states {
        for (b, right) in states {
            for (owner, claimant) in owners {
                cases.push(fixture.reward(
                    format!("offer_{left}_{right}_{claimant}"),
                    [a, b],
                    owner,
                ));
            }
        }
    }
    export("wheel-paste-acquire", cases);
}
