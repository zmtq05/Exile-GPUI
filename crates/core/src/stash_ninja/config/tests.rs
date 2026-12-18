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

#[test]
fn global_profiles_replace_tab_profiles() {
    let mut c = Config::default();
    let edit = |scope, text: &str| Edit::Profile {
        scope,
        index: 0,
        field: Field::Bot,
        text: text.into(),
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
fn profile_input_follows_upstream_checks() {
    let base = Profile {
        bot: Some(1.),
        top: Some(10.),
        unit: Some(Unit::Chaos),
    };
    let bot = |text| edit_profile(&base, Field::Bot, text).map(|p| p.bot);
    let top = |text| edit_profile(&base, Field::Top, text).map(|p| p.top);
    let unit = |text| edit_profile(&base, Field::Unit, text).map(|p| p.unit);

    assert_eq!(bot("2,5"), Some(Some(2.5)), "쉼표는 마침표로 읽는다");
    assert_eq!(bot(""), Some(None), "빈 칸은 값을 지운다");
    assert_eq!(bot("-5"), Some(Some(-5.)), "변동률 하한은 음수일 수 있다");
    assert_eq!(bot("10"), Some(Some(10.)), "하한과 상한이 같아도 된다");
    for bad in ["11", ".5", "5.", "+5", "abc", "inf"] {
        assert_eq!(bot(bad), None, "{bad}");
    }
    assert_eq!(top("0.5"), None, "상한은 하한보다 작을 수 없다");
    assert_eq!(top(""), Some(None));

    assert_eq!(unit("d"), Some(Some(Unit::Divine)));
    assert_eq!(unit("E"), Some(Some(Unit::Exalted)));
    assert_eq!(unit("%"), Some(Some(Unit::Trend)));
    assert_eq!(unit(""), Some(None), "단위를 지우면 꺼진 프로필이다");
    assert_eq!(unit("x"), None);
}

#[test]
fn invalid_profile_input_changes_nothing() {
    let mut c = Config::default();
    let before = c.clone();
    let edit = Edit::Profile {
        scope: Scope::Tab("ritual".into()),
        index: 1,
        field: Field::Unit,
        text: "q".into(),
    };
    assert!(!c.apply(&edit, gap10));
    assert_eq!(c.profiles("ritual"), before.profiles("ritual"));
}

#[test]
fn field_text_drops_trailing_zeros() {
    let p = Profile {
        bot: Some(2.50),
        top: None,
        unit: Some(Unit::Trend),
    };
    assert_eq!(field_text(&p, Field::Bot), "2.5");
    assert_eq!(field_text(&p, Field::Top), "");
    assert_eq!(field_text(&p, Field::Unit), "%");
}

#[test]
fn config_reads_partial_files() {
    let c: Config = serde_json::from_str(r#"{"tabs":{"ritual":{"gap":4}}}"#).unwrap();
    assert_eq!(c.tab("ritual").gap, Some(4));
    assert_eq!(c.tab("ritual").profiles, default_profiles(Game::Poe2));
    assert_eq!(c.global, default_profiles(Game::Poe2));
}
