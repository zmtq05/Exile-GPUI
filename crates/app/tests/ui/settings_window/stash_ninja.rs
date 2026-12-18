use super::*;
use exile_core::stash_ninja::config::{Config, Edit, ProfileText, Scope};

fn open_stash() -> (Opened, tempfile::TempDir) {
    let source = "[stash_ninja]\nenabled = true\n";
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    std::fs::write(&path, source).unwrap();
    let mut base = Settings::parse(&path, source).unwrap();
    base.game = Game::Poe2;
    let settings = SettingsStore::new(base, path, dir.path().join("search_strings.toml"), |_| {
        Ok(())
    });
    let opened = open_configured_for_game(settings, SettingsSection::StashNinja, Game::Poe2);
    let size = gpui::size(gpui::px(1400.), gpui::px(2400.));
    opened.cx.simulate_resize(size);
    opened.cx.run_until_parked();
    (opened, dir)
}

fn set_config(
    opened: &mut Opened,
    config: Result<Option<Config>, String>,
    tab: Option<(&str, i32)>,
) {
    let view = opened.view.clone();
    let tab = tab.map(|(id, gap)| (id.to_owned(), gap));
    opened
        .cx
        .update(|_, cx| view.update(cx, |view, cx| view.set_stash_config(config, tab, cx)));
    opened.cx.run_until_parked();
}

fn edits(opened: &Opened) -> Vec<Edit> {
    opened
        .events
        .borrow()
        .iter()
        .filter_map(|event| match event {
            SettingsEvent::StashNinja(edit) => Some(edit.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn stash_tab_settings_wait_for_the_loaded_config() {
    let (mut opened, _dir) = open_stash();
    assert!(opened.shows("stash-config-unloaded"));
    set_config(&mut opened, Ok(Some(Config::default())), None);
    assert!(!opened.shows("stash-config-unloaded"));
    assert!(opened.shows("stash-tab-none"));
    assert!(opened.shows("stash-use-global:false"));
}

#[test]
fn stash_tab_settings_stay_locked_when_the_file_failed() {
    let (mut opened, _dir) = open_stash();
    set_config(&mut opened, Err("읽기 실패".into()), Some(("ritual", 9)));
    assert!(opened.shows("stash-config-failed"));
    assert!(!opened.shows("stash-gap-plus"));
    assert!(!opened.shows("stash-profile-1-Unit"));
}

#[test]
fn stash_tab_buttons_send_edits() {
    let (mut opened, _dir) = open_stash();
    set_config(
        &mut opened,
        Ok(Some(Config::default())),
        Some(("ritual", 9)),
    );
    assert!(opened.shows("stash-tab:ritual"));
    assert!(opened.shows("stash-gap:9"));
    opened.click("stash-gap-plus");
    opened.click("stash-gap-minus");
    opened.click("stash-gap-reset");
    opened.click("stash-in-folder:false");
    opened.click("stash-use-global:false");
    opened.cx.run_until_parked();
    let tab = || "ritual".to_owned();
    assert_eq!(
        edits(&opened),
        [
            Edit::Gap {
                tab: tab(),
                wider: true
            },
            Edit::Gap {
                tab: tab(),
                wider: false
            },
            Edit::GapReset(tab()),
            Edit::Folder(tab()),
            Edit::UseGlobal(true),
        ]
    );
    assert!(
        opened.changes().is_empty(),
        "탭 설정은 저장할 설정이 아니다"
    );
}

fn text(unit: &str, top: &str, bot: &str) -> ProfileText {
    ProfileText {
        unit: unit.into(),
        top: top.into(),
        bot: bot.into(),
    }
}

fn type_into(opened: &mut Opened, selector: &'static str, value: &str) {
    opened.click(selector);
    opened.cx.simulate_keystrokes("ctrl-a backspace");
    opened.cx.simulate_input(value);
    opened.cx.run_until_parked();
}

#[test]
fn stash_profile_input_sends_only_valid_text() {
    let (mut opened, _dir) = open_stash();
    set_config(
        &mut opened,
        Ok(Some(Config::default())),
        Some(("ritual", 9)),
    );
    // 기본 프로필 1은 디바인 1 이상이다.
    type_into(&mut opened, "stash-profile-1-Unit", "x");
    assert!(opened.shows("stash-profile-1-Unit-invalid"));
    type_into(&mut opened, "stash-profile-1-Unit", "c");
    assert!(opened.shows("stash-profile-1-Unit"));
    let scope = || Scope::Tab("ritual".into());
    assert_eq!(
        edits(&opened),
        [
            Edit::Profile {
                scope: scope(),
                index: 0,
                text: text("", "", "1"),
            },
            Edit::Profile {
                scope: scope(),
                index: 0,
                text: text("", "", "1"),
            },
            Edit::Profile {
                scope: scope(),
                index: 0,
                text: text("c", "", "1"),
            },
        ],
        "'x'는 보내지 않고, 단위를 지운 빈 칸(두 번 지움)과 'c'는 보낸다. 앱이 없어 저장값은 그대로다"
    );
}

#[test]
fn stash_profile_range_is_sent_once_it_fits() {
    let (mut opened, _dir) = open_stash();
    set_config(
        &mut opened,
        Ok(Some(Config::default())),
        Some(("ritual", 9)),
    );
    // 기본 프로필 2는 카오스 10 이상이다. 상한 5는 하한보다 작아 둘 다 빨갛고 보내지 않는다.
    type_into(&mut opened, "stash-profile-2-Top", "5");
    assert!(opened.shows("stash-profile-2-Top-invalid"));
    assert!(opened.shows("stash-profile-2-Bot-invalid"));
    assert!(edits(&opened).is_empty());
    type_into(&mut opened, "stash-profile-2-Top", "20");
    assert!(opened.shows("stash-profile-2-Bot"));
    assert_eq!(
        edits(&opened).last(),
        Some(&Edit::Profile {
            scope: Scope::Tab("ritual".into()),
            index: 1,
            text: text("c", "20", "10"),
        })
    );
}

#[test]
fn stash_global_profiles_replace_the_tab_profiles() {
    let (mut opened, _dir) = open_stash();
    let config = Config {
        use_global: true,
        ..Config::default()
    };
    set_config(&mut opened, Ok(Some(config)), Some(("ritual", 9)));
    assert!(opened.shows("stash-use-global:true"));
    type_into(&mut opened, "stash-profile-2-Bot", "3");
    assert_eq!(
        edits(&opened).last(),
        Some(&Edit::Profile {
            scope: Scope::Global,
            index: 1,
            text: text("c", "", "3"),
        })
    );
}
