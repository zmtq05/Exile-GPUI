use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use exile_core::datapack::DataPack;
use exile_core::guide::conditions::Conditions;
use exile_core::guide::parse_file;
use exile_core::guide::placeholder::{Piece, TemplateError, parse_template, render};
use exile_core::guide::suggest::suggest;
use exile_core::guide::view::{Guide, guide_files_in, read_guide_files, visible_steps};

fn manifest() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf()
}

fn act(n: u8) -> exile_core::guide::GuideFile {
    let path = manifest().join(format!("tests/fixtures/guide/valid/act-{n}.toml"));
    let text = std::fs::read_to_string(&path).unwrap();
    parse_file(&path, &text).unwrap()
}

#[test]
fn hidden_steps_not_listed() {
    let guide = Guide::new(vec![act(1)]);
    let start = Conditions {
        league_start: true,
        ..Conditions::default()
    };
    let later = Conditions {
        league_start: false,
        ..Conditions::default()
    };
    let has = |c: &Conditions| {
        visible_steps(&guide, c, None)
            .iter()
            .any(|v| v.step.id.as_str() == "a1-005")
    };
    assert!(!has(&start));
    assert!(has(&later));
    assert!(
        visible_steps(&guide, &start, None)
            .iter()
            .all(|v| !v.skipped)
    );
}

#[test]
fn order_across_acts() {
    let guide = Guide::new(vec![act(2), act(1)]);
    let steps = visible_steps(&guide, &Conditions::default(), None);
    assert_eq!(steps[0].act, 1);
    assert_eq!(steps[0].step.id.as_str(), "a1-001");
    assert_eq!(steps[0].section_id, "twilight-strand-and-town");
    assert_eq!(steps.last().unwrap().act, 2);
}

#[test]
fn render_applies_particle() {
    let pack = DataPack::load(&manifest().join("tests/fixtures/datapack-mini")).unwrap();
    let refs = BTreeMap::from([(
        "boss".to_owned(),
        "monster:Metadata/Monsters/ZombieBoss/ZombieBossHillockNormal".to_owned(),
    )]);
    for (text, expected) in [
        ("{boss:을} 처치", "힐록을 처치"),
        ("Kill {boss}", "Kill 힐록"),
    ] {
        let pieces = parse_template(text).unwrap();
        assert_eq!(render(&pieces, &refs, &pack.names), expected);
    }
}

#[test]
fn missing_name_keeps_slot_without_particle() {
    let pack = DataPack::load(&manifest().join("tests/fixtures/datapack-mini")).unwrap();
    let pieces = parse_template("{boss:을} 처치").unwrap();
    for refs in [
        BTreeMap::new(),
        BTreeMap::from([("boss".to_owned(), "monster:missing".to_owned())]),
        BTreeMap::from([("boss".to_owned(), "invalid".to_owned())]),
    ] {
        assert_eq!(render(&pieces, &refs, &pack.names), "{boss} 처치");
    }
}

#[test]
fn template_errors() {
    assert_eq!(parse_template("{a"), Err(TemplateError::Unclosed { at: 0 }));
    assert_eq!(
        parse_template("x{}"),
        Err(TemplateError::EmptyName { at: 1 })
    );
    assert_eq!(
        parse_template("{a:의}"),
        Err(TemplateError::UnknownParticle {
            at: 0,
            text: "의".to_owned()
        })
    );
    assert_eq!(
        parse_template("}"),
        Err(TemplateError::StrayClose { at: 0 })
    );
    assert_eq!(
        parse_template("{{x}}"),
        Ok(vec![Piece::Text("{x}".to_owned())])
    );
}

#[test]
fn particles_accept_either_form() {
    let a = parse_template("{x:을}").unwrap();
    let b = parse_template("{x:를}").unwrap();
    assert_eq!(a, b);
    assert_eq!(
        parse_template("{x:으로}").unwrap(),
        parse_template("{x:로}").unwrap()
    );
}

#[test]
fn suggest_ranks_and_limits() {
    let rows = [
        ("1_1_3", "The Mud Flats", "갯벌"),
        ("1_1_3a", "The Fetid Pool", "웅덩이"),
        ("9_9_9_9_9", "Far", "먼"),
    ];
    let got = suggest("1_1_31", rows.into_iter());
    assert_eq!(got, vec!["1_1_3".to_owned(), "1_1_3a".to_owned()]);
}

#[test]
fn guide_files_sorted_by_number() {
    let dir = std::env::temp_dir().join(format!("guide-files-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for name in [
        "act-10.toml",
        "act-2.toml",
        "act-1.toml",
        "notes.toml",
        "act-x.toml",
    ] {
        std::fs::write(dir.join(name), "").unwrap();
    }
    let names: Vec<String> = guide_files_in(&dir)
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["act-1.toml", "act-2.toml", "act-10.toml"]);
    assert!(guide_files_in(&dir.join("missing")).is_empty());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn read_guide_files_collects_diagnostics() {
    let valid = manifest().join("tests/fixtures/guide/valid");
    let ok = read_guide_files(&guide_files_in(&valid)).unwrap();
    assert_eq!(ok.files.len(), 2);

    let bad = manifest().join("tests/fixtures/guide/bad_icon.toml");
    let gone = manifest().join("tests/fixtures/guide/does-not-exist.toml");
    let err = read_guide_files(&[bad, gone.clone()]).unwrap_err();
    assert_eq!(err.len(), 2);
    assert_eq!(err[1].file, gone);
    assert_eq!(err[1].line, 1);
}

#[test]
fn empty_name_wins_over_particle() {
    assert_eq!(
        parse_template("{:의}"),
        Err(TemplateError::EmptyName { at: 0 })
    );
}

fn reward_guide(optional: bool) -> Guide {
    let mut file = act(1);
    file.sections.truncate(1);
    file.sections[0].steps.truncate(1);
    let step = &mut file.sections[0].steps[0];
    step.optional = optional;
    step.reward_offers = vec!["second".into(), "first".into()];
    Guide::new(vec![file])
}

#[test]
fn acquisition_lines_do_not_create_steps() {
    use exile_core::acquire::{AcquireLine, BuildPlan, Source};
    let guide = reward_guide(false);
    let line = |gem: &str| AcquireLine {
        gem: gem.into(),
        source: Source::Vendor,
        npc: "Npc".into(),
    };
    let build = BuildPlan {
        lines_by_offer: BTreeMap::from([
            ("first".into(), vec![line("A")]),
            ("second".into(), vec![line("B"), line("C")]),
        ]),
        ..BuildPlan::default()
    };
    let view = visible_steps(&guide, &Conditions::default(), Some(&build));
    assert_eq!(view.len(), 1);
    let copy = view[0];
    assert!(std::ptr::eq(
        copy.step,
        &guide.files[0].sections[0].steps[0]
    ));
    assert_eq!(copy.step.id.as_str(), "a1-001");
    assert_eq!(
        copy.acquisition_lines()
            .map(|line| line.gem.as_str())
            .collect::<Vec<_>>(),
        ["B", "C", "A"]
    );
    assert!(!copy.skipped);
}

#[test]
fn optional_reward_without_targets_is_hidden() {
    let guide = reward_guide(true);
    let build = exile_core::acquire::BuildPlan::default();
    assert!(visible_steps(&guide, &Conditions::default(), Some(&build)).is_empty());
}

#[test]
fn nonoptional_reward_without_targets_is_skipped() {
    let guide = reward_guide(false);
    let build = exile_core::acquire::BuildPlan::default();
    let view = visible_steps(&guide, &Conditions::default(), Some(&build));
    assert_eq!(view.len(), 1);
    assert!(view[0].skipped);
}

#[test]
fn non_reward_optional_step_is_not_hidden() {
    let mut guide = reward_guide(true);
    guide.files[0].sections[0].steps[0].reward_offers.clear();
    let build = exile_core::acquire::BuildPlan::default();
    let view = visible_steps(&guide, &Conditions::default(), Some(&build));
    assert_eq!(view.len(), 1);
    assert!(!view[0].skipped);
}

#[test]
fn no_pob_preserves_old_view() {
    let guide = Guide::new(vec![act(1), act(2)]);
    for conditions in exile_core::guide::all_combinations() {
        let expected: Vec<_> = guide
            .files
            .iter()
            .flat_map(|f| &f.sections)
            .flat_map(|s| &s.steps)
            .filter(|s| s.when.matches(&conditions))
            .map(|s| &s.id)
            .collect();
        let view = visible_steps(&guide, &conditions, None);
        assert_eq!(
            view.iter().map(|v| &v.step.id).collect::<Vec<_>>(),
            expected
        );
        assert!(
            view.iter()
                .all(|v| !v.skipped && v.acquisition_lines().next().is_none())
        );
    }
}
