use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::OnceLock;

use exile_core::datapack::DataPack;
use exile_core::game::Game;
use exile_core::pob::{self, Pob, TreeSpec};
use exile_core::tree::ascendancy_index;
use exile_core::tree::data::TreeData;
use exile_core::tree::sets::{TreeDiff, ascendancy_views, diff, lab};
use serde::Deserialize;

#[derive(Deserialize)]
struct ExpectedSets {
    #[serde(flatten)]
    main: ExpectedDiff,
    missing: usize,
    mastery_ordinals: BTreeMap<u32, usize>,
    ascendancy_views: BTreeMap<String, ExpectedDiff>,
}

#[derive(Deserialize)]
struct ExpectedDiff {
    keep: BTreeSet<u32>,
    add: BTreeSet<u32>,
    remove: BTreeSet<u32>,
}

impl ExpectedDiff {
    fn with_missing(self, missing: usize) -> TreeDiff {
        TreeDiff {
            keep: self.keep,
            add: self.add,
            remove: self.remove,
            missing,
            ..TreeDiff::default()
        }
    }
}

fn expected() -> ExpectedSets {
    serde_json::from_str(include_str!("../fixtures/tree/expected_sets.json")).unwrap()
}

fn fixed_pob() -> &'static Pob {
    static POB: OnceLock<Pob> = OnceLock::new();
    POB.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let pack = DataPack::load(&root.join("datapack-mini"), Game::Poe1).unwrap();
        pob::parse(include_str!("../fixtures/pob/fixed_build.xml"), &pack).unwrap()
    })
}

fn data() -> &'static TreeData {
    static DATA: OnceLock<TreeData> = OnceLock::new();
    DATA.get_or_init(|| {
        TreeData::from_json(include_bytes!("../fixtures/tree/data-3.29.1.json")).unwrap()
    })
}

fn spec(nodes: impl IntoIterator<Item = u32>) -> TreeSpec {
    TreeSpec {
        title: Default::default(),
        tree_version: "3_29".into(),
        nodes: nodes.into_iter().collect(),
        mastery_effects: BTreeMap::new(),
        class_id: 0,
        ascendancy_id: 0,
        start_level: None,
    }
}

#[test]
fn main_view_matches_expected() {
    let pob = fixed_pob();
    let expected = expected();
    let d = diff(Some(&pob.specs[6]), &pob.specs[7], data());
    let mut main = expected.main.with_missing(expected.missing);
    main.mastery_ordinals = expected.mastery_ordinals;
    assert_eq!(d, main);
    let all = d.all();
    assert_eq!(all.len(), 129);
    assert!(all.contains(&4367) && all.contains(&1215) && all.contains(&1031));
}

#[test]
fn ascendancy_numbers_index_only_the_four_views() {
    assert_eq!(
        [0, 1, 2, 3, 4, 5, u8::MAX].map(ascendancy_index),
        [None, Some(0), Some(1), Some(2), Some(3), None, None]
    );
}

#[test]
fn ascendancy_views_match_expected() {
    let pob = fixed_pob();
    assert_eq!(pob.specs.len(), 9);
    let mut expected = expected().ascendancy_views;
    assert_eq!(
        ascendancy_views(&pob.specs, data()),
        ["1", "2", "3", "4"].map(|key| expected.remove(key).map(|d| d.with_missing(0)))
    );
    assert!(expected.is_empty());
}

#[test]
fn clusters_never_drawn_or_counted_missing() {
    let data = data();
    let regular = spec([2491]);
    let with_clusters = spec([65536, 65600, 36931, 2491]);
    for (prev, cur) in [(&regular, &with_clusters), (&with_clusters, &regular)] {
        assert_eq!(
            diff(Some(prev), cur, data),
            TreeDiff {
                keep: BTreeSet::from([2491]),
                ..TreeDiff::default()
            }
        );
    }
}

#[test]
fn mastery_ordinal_uses_tree_effect_order() {
    let data = data();
    let mastery = &data.nodes[&1215];
    assert_eq!(mastery.mastery_ordinal(46099), Some(2));
    assert_eq!(mastery.mastery_ordinal(0), None);
    assert_eq!(data.nodes[&861].mastery_ordinal(46099), None);
}

#[test]
fn mastery_effect_change_is_add_and_uses_current_ordinal() {
    let data = data();
    let mut prev = spec([1215, 12125, 861]);
    let mut cur = spec([1215, 12125, 861, 26393, 30393]);
    prev.mastery_effects = BTreeMap::from([(1215, 11541), (12125, 34242), (861, 1)]);
    cur.mastery_effects = BTreeMap::from([(1215, 46099), (12125, 34242), (861, 2), (26393, 0)]);
    let d = diff(Some(&prev), &cur, data);
    assert_eq!(d.keep, BTreeSet::from([861, 12125]));
    assert_eq!(d.add, BTreeSet::from([1215, 26393, 30393]));
    assert!(d.remove.is_empty());
    assert_eq!(d.mastery_ordinals, BTreeMap::from([(1215, 2), (12125, 2)]));
}

#[test]
fn first_spec_has_empty_prev() {
    let pob = fixed_pob();
    let d = diff(None, &pob.specs[0], data());
    assert!(d.keep.is_empty());
    assert!(d.remove.is_empty());
    assert_eq!(
        d.add,
        BTreeSet::from([
            8135, 8948, 11128, 11420, 11659, 17579, 21934, 27203, 27929, 33296, 36774, 48362,
            54447, 57264,
        ])
    );
}

#[test]
fn unknown_node_counts_missing() {
    let data = data();
    let unknown = spec([64000]);
    let empty = spec([]);
    for (prev, cur) in [(&unknown, &empty), (&empty, &unknown), (&unknown, &unknown)] {
        let d = diff(Some(prev), cur, data);
        assert_eq!(d.missing, 1);
        assert!(d.all().is_empty());
    }
}

#[test]
fn lab_counts_start_but_not_free_choices_or_bloodlines() {
    let data = TreeData::from_json(
        br#"{
            "groups": {},
            "nodes": {
                "1": {"ascendancyName": "Champion", "isAscendancyStart": true, "isFreeAllocate": true},
                "2": {"ascendancyName": "Champion"},
                "3": {"ascendancyName": "Champion", "isMultipleChoiceOption": true},
                "4": {"ascendancyName": "Champion", "isFreeAllocate": true},
                "5": {"ascendancyName": "Champion", "isMultipleChoiceOption": true, "isFreeAllocate": true},
                "6": {"ascendancyName": "Oshabi", "isBloodline": true},
                "7": {"ascendancyName": "Oshabi", "isBloodline": true},
                "8": {}
            },
            "constants": {"skillsPerOrbit": [], "orbitRadii": []}
        }"#,
    )
    .unwrap();
    let spec = spec(1..=8);
    assert_eq!(lab(&spec, &data), 1);
    let [first, ..] = ascendancy_views([&spec], &data);
    assert_eq!(first.unwrap().add, BTreeSet::from([1, 2, 3, 4, 5]));
}
