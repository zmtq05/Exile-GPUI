use std::fs;

use exile_core::{
    datapack::{DataPack, GemColor, GemKind},
    game::Game,
    gem_cut::{AttributeSummary, for_set},
    guide::sources::file_hash,
    pob,
};

use super::mini_pack;

#[test]
fn only_a_missing_engraving_tier_falls_back_to_the_required_level() {
    let fixture = mini_pack();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir(root.join("game")).unwrap();
    for file in ["game/gems.json", "game/names.json"] {
        fs::copy(fixture.dir.join(file), root.join(file)).unwrap();
    }
    let tiers = "game/gem_tiers.json";
    fs::write(
        root.join(tiers),
        r#"{"Metadata/Items/Gems/SkillGemFireball":0}"#,
    )
    .unwrap();
    let hash = file_hash(&root.join(tiers)).unwrap();
    let mut meta = fixture.meta;
    meta.game = Game::Poe2;
    meta.files = [(tiers.to_owned(), format!("sha256:{hash}"))].into();
    fs::write(root.join("meta.json"), serde_json::to_vec(&meta).unwrap()).unwrap();
    let pack = DataPack::load(root, Game::Poe2).unwrap();
    let build = pob::parse(
        r#"<PathOfBuilding2><Build className="Witch"/><Skills><SkillSet id="1">
            <Skill active="true"><Gem nameSpec="Fireball"/><Gem nameSpec="Flame Wall"/></Skill>
        </SkillSet></Skills></PathOfBuilding2>"#,
        &pack,
    )
    .unwrap();

    let set = &build.skill_sets[0];
    for level in [Some(3), None] {
        let all = for_set(set, GemKind::Skill, &pack, &[], level, false).unwrap();
        let rows = &all.groups[0].gems;
        assert_eq!(
            rows.iter()
                .map(|row| (row.name, row.cuttable))
                .collect::<Vec<_>>(),
            [("화염구", false), ("화염 벽", true)]
        );
        let eligible = for_set(set, GemKind::Skill, &pack, &[], level, true).unwrap();
        assert_eq!(eligible.all_patterns, ["^(화염.벽)$"]);
    }
}

#[test]
fn concentration_requires_three_gems_and_at_least_two_thirds_of_one_color() {
    let mut summary = AttributeSummary::default();
    summary.intelligence.gem_count = 2;
    assert_eq!(summary.concentrated(), None);

    summary.strength.gem_count = 1;
    assert_eq!(summary.concentrated(), Some(GemColor::Int));

    summary.dexterity.gem_count = 1;
    assert_eq!(summary.concentrated(), None);
}
