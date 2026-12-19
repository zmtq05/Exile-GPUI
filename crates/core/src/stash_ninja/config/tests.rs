use super::*;

fn gap10(_: &str) -> i32 {
    10
}

#[test]
fn gap_steps_from_the_default_and_stops_at_zero() {
    let mut c = Config::default();
    let wider = Edit::Gap {
        tab: "currency1".into(),
        wider: true,
    };
    let narrower = Edit::Gap {
        tab: "currency1".into(),
        wider: false,
    };
    assert!(c.apply(&wider, gap10));
    assert_eq!(c.tab("currency1").gap, Some(11));
    assert!(c.apply(&narrower, gap10));
    assert_eq!(c.tab("currency1").gap, Some(10));

    c.tabs.get_mut("currency1").unwrap().gap = Some(0);
    assert!(!c.apply(&narrower, gap10), "상류는 0에서 더 줄이지 않는다");
    assert_eq!(c.tab("currency1").gap, Some(0));

    assert!(c.apply(&Edit::GapReset("currency1".into()), gap10));
    assert_eq!(c.tab("currency1").gap, None);
    assert!(!c.apply(&Edit::GapReset("currency1".into()), gap10));
}

#[test]
fn folder_toggles_the_whole_folder_group() {
    let mut c = Config::default();
    assert!(c.apply(&Edit::Folder("idols".into()), gap10));
    for tab in ["runes1", "runes2", "soulcores", "idols"] {
        assert!(c.tab(tab).in_folder, "{tab}");
    }
    assert!(!c.tab("currency1").in_folder);
    assert!(c.apply(&Edit::Folder("runes1".into()), gap10));
    assert!(!c.tab("idols").in_folder);
}

fn text(unit: &str, top: &str, bot: &str) -> ProfileText {
    ProfileText {
        unit: unit.into(),
        top: top.into(),
        bot: bot.into(),
    }
}

#[test]
fn global_profiles_replace_tab_profiles() {
    let mut c = Config::default();
    let edit = |scope, bot: &str| Edit::Profile {
        scope,
        index: 0,
        text: text("d", "", bot),
    };
    assert!(c.apply(&edit(Scope::Tab("ritual".into()), "3"), gap10));
    assert!(c.apply(&edit(Scope::Global, "7"), gap10));
    assert_eq!(c.profiles("ritual")[0].bot, Some(3.));
    assert!(c.apply(&Edit::UseGlobal(true), gap10));
    assert_eq!(c.profiles("ritual")[0].bot, Some(7.));
    assert_eq!(c.profiles("abyss")[0].bot, Some(7.));
    assert!(!c.apply(&Edit::UseGlobal(true), gap10));
}

#[test]
fn profile_text_follows_upstream_checks() {
    let bot = |bot: &str| text("c", "10", bot).parse(Game::Poe2).map(|p| p.bot);
    assert_eq!(bot("2,5"), Some(Some(2.5)), "쉼표는 마침표로 읽는다");
    assert_eq!(bot(""), Some(None), "빈 칸은 값을 지운다");
    assert_eq!(bot("-5"), Some(Some(-5.)), "변동률 하한은 음수일 수 있다");
    assert_eq!(bot("10"), Some(Some(10.)), "하한과 상한이 같아도 된다");
    for bad in ["11", ".5", "5.", "+5", "abc", "inf"] {
        assert_eq!(bot(bad), None, "{bad}");
    }
    let unit = |unit: &str| text(unit, "", "").parse(Game::Poe2).map(|p| p.unit);
    assert_eq!(unit("d"), Some(Some(Unit::Divine)));
    assert_eq!(unit("E"), Some(Some(Unit::Exalted)));
    assert_eq!(unit("%"), Some(Some(Unit::Trend)));
    assert_eq!(unit(""), Some(None), "단위를 지우면 꺼진 프로필이다");
    assert_eq!(unit("x"), None);
}

#[test]
fn a_range_is_checked_as_a_whole() {
    // 저장값 1~5c에서 하한을 10으로 쓰면 둘 다 빨갛고, 상한을 20으로 올리면 10~20으로 함께 받는다.
    let mut t = ProfileText::of(&Profile {
        bot: Some(1.),
        top: Some(5.),
        unit: Some(Unit::Chaos),
    });
    t.set(Field::Bot, "10".into());
    assert_eq!(t.parse(Game::Poe2), None);
    assert!(t.invalid(Field::Bot, Game::Poe2) && t.invalid(Field::Top, Game::Poe2));
    assert!(!t.invalid(Field::Unit, Game::Poe2));
    t.set(Field::Top, "20".into());
    let p = t.parse(Game::Poe2).unwrap();
    assert_eq!((p.bot, p.top), (Some(10.), Some(20.)));
    assert!(!t.invalid(Field::Bot, Game::Poe2) && !t.invalid(Field::Top, Game::Poe2));
    // 받을 수 없는 글은 그 칸만 빨갛다.
    t.set(Field::Top, "2.".into());
    assert!(t.invalid(Field::Top, Game::Poe2) && !t.invalid(Field::Bot, Game::Poe2));
}

#[test]
fn invalid_profile_text_changes_nothing() {
    let mut c = Config::default();
    let before = c.clone();
    let edit = Edit::Profile {
        scope: Scope::Tab("ritual".into()),
        index: 1,
        text: text("q", "", ""),
    };
    assert!(!c.apply(&edit, gap10));
    assert_eq!(c.profiles("ritual"), before.profiles("ritual"));
}

#[test]
fn profile_text_drops_trailing_zeros() {
    let t = ProfileText::of(&Profile {
        bot: Some(2.50),
        top: None,
        unit: Some(Unit::Trend),
    });
    assert_eq!(t, text("%", "", "2.5"));
}

#[test]
fn config_reads_partial_files() {
    let c = Config::from_json(br#"{"tabs":{"ritual":{"gap":4}}}"#, Game::Poe2).unwrap();
    assert_eq!(c.tab("ritual").gap, Some(4));
    assert_eq!(c.tab("ritual").profiles, default_profiles(Game::Poe2));
    assert_eq!(c.global, default_profiles(Game::Poe2));
}

#[test]
fn bookmarks_count_up_and_down_only_on_bookmarking_tabs() {
    let mut c = Config::default();
    assert!(
        !c.bookmark("ritual", 0, "Omen", true),
        "북마크를 켜지 않은 탭"
    );
    assert!(c.apply(&Edit::Bookmarking("ritual".into()), gap10));
    assert!(c.any_bookmarking());
    assert!(c.bookmark("ritual", 0, "Omen", true));
    assert!(c.bookmark("ritual", 0, "Omen", true));
    assert_eq!(c.tab("ritual").bookmarks[0]["Omen"], 2);
    assert!(c.tab("ritual").bookmarks[1].is_empty(), "묶음마다 따로다");
    assert!(c.bookmark("ritual", 0, "Omen", false));
    assert_eq!(c.tab("ritual").bookmarks[0]["Omen"], 1);
    assert!(c.bookmark("ritual", 0, "Omen", false));
    assert!(
        !c.tab("ritual").bookmarks[0].contains_key("Omen"),
        "1개에서 빼면 지운다"
    );
    assert!(
        !c.bookmark("ritual", 0, "Omen", false),
        "없는 아이템은 빼지 않는다"
    );
    assert!(!c.bookmark("ritual", 5, "Omen", true), "묶음은 다섯 개다");
    assert!(c.apply(&Edit::Bookmarking("ritual".into()), gap10));
    assert!(!c.any_bookmarking());
}

#[test]
fn bookmark_regex_follows_upstream() {
    assert_eq!(
        bookmark_regex(["Omen of Amelioration", "Divine Orb"]),
        "^(.*Amelioration|Divine.Orb)$"
    );
    assert_eq!(bookmark_regex(["신성한 오브"]), "^(신성한.오브)$");
}

#[test]
fn poe1_config_uses_poe1_defaults_folders_and_units() {
    let mut c = Config::new(Game::Poe1);
    assert_eq!(c.global, default_profiles(Game::Poe1));
    assert_eq!(c.tab("delve").profiles, default_profiles(Game::Poe1));
    assert!(c.apply(&Edit::Folder("threads".into()), |_| 0));
    assert!(c.tab("fragments").in_folder && c.tab("threads").in_folder);
    assert_eq!(c.tab("fragments").profiles, default_profiles(Game::Poe1));
    // 상류 PoE1 프로필 단위는 c·d·%만 받는다.
    let text = |unit: &str| ProfileText {
        unit: unit.into(),
        ..ProfileText::default()
    };
    assert_eq!(text("e").parse(Game::Poe1), None);
    assert!(text("e").invalid(Field::Unit, Game::Poe1));
    assert!(text("d").parse(Game::Poe1).is_some());
    assert!(text("e").parse(Game::Poe2).is_some());
    assert!(!c.apply(
        &Edit::Profile {
            scope: Scope::Global,
            index: 0,
            text: text("e"),
        },
        |_| 0
    ));
}
