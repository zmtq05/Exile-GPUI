use std::{fs, path::Path};

use exile_core::{
    DiagnosticKind,
    guide::{
        Bandit, Conditions, Icon, TemplateError, parse_template, render_spans,
        schema::hint_pack_path,
        sources::{SourceDirs, load_guide},
    },
};

use super::{first_act, mini_pack};

#[test]
fn duplicate_steps_are_a_copy_conflict_only_when_both_acts_are_user_copies() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/guide/duplicate_id");
    let root = tempfile::tempdir().unwrap();
    let mut pack = mini_pack();
    pack.dir = root.path().to_owned();
    let originals = pack.dir.join("guide");
    let copies = root.path().join("copies");
    fs::create_dir(&originals).unwrap();
    fs::create_dir(&copies).unwrap();
    fs::copy(fixture.join("act-1.toml"), originals.join("act-1.toml")).unwrap();
    fs::copy(fixture.join("act-2.toml"), copies.join("act-2.toml")).unwrap();

    let dirs = SourceDirs {
        guide_dir: None,
        user_dir: &copies,
        pack_dir: &pack.dir,
    };
    let conflict = || {
        let errors = load_guide(&dirs, &pack).unwrap_err();
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert_eq!(errors[0].file, copies.join("act-2.toml"));
        errors[0].kind
    };
    assert_eq!(conflict(), DiagnosticKind::DuplicateId);
    fs::copy(originals.join("act-1.toml"), copies.join("act-1.toml")).unwrap();
    assert_eq!(conflict(), DiagnosticKind::ConflictingCopies);
}

#[test]
fn toggling_optional_steps_preserves_progress_unless_the_route_also_changes() {
    let previous = Conditions::default();
    let show_more = Conditions {
        optionals: true,
        ..previous
    };
    assert!(!show_more.requires_progress_reset(previous));
    assert!(!previous.requires_progress_reset(show_more));

    for next in [
        Conditions {
            bandit: Bandit::Oak,
            ..show_more
        },
        Conditions {
            league_start: false,
            ..show_more
        },
        Conditions {
            library: true,
            ..show_more
        },
    ] {
        assert!(next.requires_progress_reset(previous), "{next:?}");
    }
}

#[test]
fn vocatives_follow_the_localized_name_regardless_of_the_template_spelling() {
    let refs = [
        ("npc".into(), "npc:Metadata/NPC/Act1/Nessa".into()),
        (
            "boss".into(),
            "monster:Metadata/Monsters/ZombieBoss/ZombieBossHillockNormal".into(),
        ),
    ]
    .into();
    let pieces = parse_template("{npc:아}! {boss:야}!").unwrap();
    let line: String = render_spans(&pieces, &refs, &mini_pack())
        .into_iter()
        .map(|span| span.text)
        .collect();
    assert_eq!(line, "네사야! 힐록아!");
}

#[test]
fn nested_placeholder_reports_the_first_unclosed_brace_after_korean_text() {
    assert_eq!(
        parse_template("도착 {area{npc}"),
        Err(TemplateError::Unclosed {
            at: "도착 ".len()
        })
    );
}

#[test]
fn hint_images_need_a_nonblank_file_stem() {
    for invalid in ["", "   ", ".", ".."] {
        assert_eq!(hint_pack_path(invalid), None, "{invalid:?}");
    }
    assert_eq!(
        hint_pack_path("갈림길").as_deref(),
        Some(Path::new("hints/갈림길.jpg"))
    );
}

#[test]
fn logout_shares_the_town_icon_and_directions_use_numbered_assets() {
    assert_eq!(Icon::Logout.pack_path(), "icons/town.png");
    assert_eq!(Icon::Town.pack_path(), Icon::Logout.pack_path());
    assert_eq!(Icon::Dir3.pack_path(), "icons/dir_3.png");
}

#[test]
fn page_starts_follow_visible_steps_after_a_filter_change() {
    use exile_core::guide::{Guide, view::page_starts, visible_steps};

    let mut act = first_act();
    act.sections.truncate(1);
    act.sections[0].pages[0].steps[1].when.library = Some(true);
    let guide = Guide::new(vec![act]);
    for (library, expected) in [(true, [0, 2]), (false, [0, 1])] {
        let conditions = Conditions {
            library,
            ..Conditions::default()
        };
        let view = visible_steps(&guide, &conditions, None);
        assert_eq!(page_starts(&view), expected);
    }
}
