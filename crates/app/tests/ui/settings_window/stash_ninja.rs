use super::*;
use exile_core::stash_ninja::config::{Config, Edit, Field, ProfileText, Scope};

fn open_stash() -> (Opened, tempfile::TempDir) {
    open_stash_for(Game::Poe2)
}

fn open_stash_for(game: Game) -> (Opened, tempfile::TempDir) {
    let source = "[stash_ninja]\nenabled = true\n";
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    std::fs::write(&path, source).unwrap();
    let mut base = Settings::parse(&path, source).unwrap();
    base.game = game;
    let settings = SettingsStore::new(base, path, dir.path().join("search_strings.toml"), |_| {
        Ok(())
    });
    let opened = open_configured_for_game(settings, SettingsSection::StashNinja, game);
    let size = gpui::size(gpui::px(1400.), gpui::px(2400.));
    opened.cx.simulate_resize(size);
    opened.cx.run_until_parked();
    (opened, dir)
}

type Edits = std::rc::Rc<std::cell::RefCell<Vec<Edit>>>;

fn set_config(
    opened: &mut Opened,
    config: Result<Option<Config>, String>,
    tab: Option<(&str, i32)>,
) -> Edits {
    let view = opened.view.clone();
    let tab = tab.map(|(id, gap)| (id.to_owned(), gap));
    let edits = Edits::default();
    let output = edits.clone();
    let config = config.map(|c| c.map(|c| std::rc::Rc::new(std::cell::RefCell::new(c))));
    opened.cx.update(|_, cx| {
        view.update(cx, |view, cx| {
            view.set_stash_config(
                config,
                tab,
                true,
                move |edit| output.borrow_mut().push(edit.clone()),
                cx,
            )
        })
    });
    opened.cx.run_until_parked();
    edits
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
fn detached_stash_blocks_global_edits_until_reattached() {
    let (mut opened, _dir) = open_stash();
    let config = std::rc::Rc::new(std::cell::RefCell::new(Config::default()));
    for attached in [false, true] {
        opened.view.update(opened.cx, |view, cx| {
            view.set_stash_config(Ok(Some(config.clone())), None, attached, |_| {}, cx)
        });
        opened.cx.run_until_parked();
        opened.click("stash-use-global:false");
        assert_eq!(config.borrow().use_global, attached);
    }
}

#[test]
fn stash_tab_buttons_send_edits() {
    let (mut opened, _dir) = open_stash();
    let changes = set_config(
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
    opened.click("stash-bookmarking:false");
    opened.click("stash-use-global:false");
    opened.cx.run_until_parked();
    let tab = || "ritual".to_owned();
    assert_eq!(
        changes.borrow().as_slice(),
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
            Edit::Bookmarking(tab()),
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
    let changes = set_config(
        &mut opened,
        Ok(Some(Config::default())),
        Some(("ritual", 9)),
    );
    // 기본 프로필 1은 디바인 1 이상이다.
    type_into(&mut opened, "stash-profile-1-Unit", "x");
    assert!(opened.shows("stash-profile-1-Unit-invalid"));
    type_into(&mut opened, "stash-profile-1-Unit", "c");
    assert!(opened.shows("stash-profile-1-Unit-valid"));
    let scope = || Scope::Tab("ritual".into());
    assert_eq!(
        changes.borrow().as_slice(),
        [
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
        "'x'는 보내지 않고, 단위를 지운 빈 칸과 'c'는 보낸다. 같은 빈 칸은 두 번 보내지 않는다"
    );
}

#[test]
fn stash_profile_range_is_sent_once_it_fits() {
    let (mut opened, _dir) = open_stash();
    let changes = set_config(
        &mut opened,
        Ok(Some(Config::default())),
        Some(("ritual", 9)),
    );
    // 기본 프로필 2는 카오스 10 이상이다. 상한 5는 하한보다 작아 둘 다 빨갛고 보내지 않는다.
    type_into(&mut opened, "stash-profile-2-Top", "5");
    assert!(opened.shows("stash-profile-2-Top-invalid"));
    assert!(opened.shows("stash-profile-2-Bot-invalid"));
    assert!(changes.borrow().as_slice().is_empty());
    type_into(&mut opened, "stash-profile-2-Top", "20");
    assert!(opened.shows("stash-profile-2-Bot-valid"));
    assert_eq!(
        changes.borrow().as_slice().last(),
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
    let changes = set_config(&mut opened, Ok(Some(config)), Some(("ritual", 9)));
    assert!(opened.shows("stash-use-global:true"));
    type_into(&mut opened, "stash-profile-2-Bot", "3");
    assert_eq!(
        changes.borrow().as_slice().last(),
        Some(&Edit::Profile {
            scope: Scope::Global,
            index: 1,
            text: text("c", "", "3"),
        })
    );
}

#[test]
fn stash_profile_rapid_revert_updates_model_and_input() {
    let (mut opened, _dir) = open_stash();
    let config = std::rc::Rc::new(std::cell::RefCell::new(Config::default()));
    opened.view.update(opened.cx, |view, cx| {
        view.set_stash_config(
            Ok(Some(config.clone())),
            Some(("ritual".into(), 9)),
            true,
            |_| {},
            cx,
        )
    });
    type_into(&mut opened, "stash-profile-2-Top", "20");
    assert_eq!(config.borrow().tab("ritual").profiles[1].top, Some(20.));
    type_into(&mut opened, "stash-profile-2-Top", "");
    assert_eq!(config.borrow().tab("ritual").profiles[1].top, None);
    assert!(opened.shows("stash-profile-2-Top-valid"));
    assert!(opened.view.read_with(opened.cx, |v, cx| {
        v.stash_profile_input(1, Field::Top)
            .unwrap()
            .read(cx)
            .text()
            .is_empty()
    }));
}

#[test]
fn stash_profile_waits_for_composition_even_on_a_reply() {
    let (mut opened, _dir) = open_stash();
    set_config(
        &mut opened,
        Ok(Some(Config::default())),
        Some(("ritual", 9)),
    );
    let input = opened.view.read_with(opened.cx, |view, _| {
        view.stash_profile_input(1, Field::Top).unwrap().clone()
    });
    opened.click("stash-profile-2-Top");
    input.update_in(opened.cx, |input, window, cx| {
        input.replace_and_mark_text_in_range(None, "15", None, window, cx);
    });
    opened.cx.run_until_parked();
    assert!(input.read_with(opened.cx, |input, _| input.is_composing()));
    // 앞선 변경의 반영 응답이 와도 조합 중인 15는 보내지 않는다.
    let mut applied = Config::default();
    applied.tabs.entry("ritual".into()).or_default().profiles[1].top = Some(20.);
    let changes = set_config(&mut opened, Ok(Some(applied)), Some(("ritual", 9)));
    assert!(changes.borrow().as_slice().is_empty());
    input.update_in(opened.cx, |input, window, cx| input.unmark_text(window, cx));
    opened.cx.run_until_parked();
    assert_eq!(
        changes.borrow().as_slice(),
        [Edit::Profile {
            scope: Scope::Tab("ritual".into()),
            index: 1,
            text: text("c", "15", "10"),
        }]
    );
}

#[test]
fn stash_bookmark_colors_show_once_a_tab_bookmarks() {
    let (mut opened, _dir) = open_stash();
    set_config(
        &mut opened,
        Ok(Some(Config::default())),
        Some(("ritual", 9)),
    );
    assert!(opened.shows("settings-text_color"));
    assert!(!opened.shows("settings-bookmark_text_color"));
    let mut config = Config::default();
    config.tabs.entry("ritual".into()).or_default().bookmarking = true;
    set_config(&mut opened, Ok(Some(config)), Some(("ritual", 9)));
    assert!(opened.shows("stash-bookmarking:true"));
    assert!(opened.shows("settings-bookmark_text_color"));
    assert!(opened.shows("settings-bookmark_background_color"));
}

fn set_setting_text(opened: &mut Opened, key: SettingKey, text: &str) {
    settings_edit_input(opened, key).update(opened.cx, |input, cx| input.set_text(text, cx));
    opened.cx.run_until_parked();
}

#[test]
fn disabling_stash_prices_drops_invalid_display_drafts_so_apply_works() {
    let (mut opened, _dir) = open_stash();
    set_setting_text(&mut opened, SettingKey::StashNinjaFontSize, "49");
    set_setting_text(&mut opened, SettingKey::StashNinjaTextColor, "ZZ");
    assert!(opened.shows("settings-apply-disabled"));
    opened.click("settings-stash_ninja-enabled");
    assert!(opened.shows("settings-change-count:변경 1개"));
    assert!(!opened.shows("settings-apply-disabled"));
    assert_eq!(
        settings_edit_input(&mut opened, SettingKey::StashNinjaTextColor)
            .read_with(opened.cx, |input, _| input.text().to_owned()),
        exile_core::settings::StashNinjaSettings::default().text_color
    );
}

#[test]
fn hiding_bookmark_colors_drops_their_invalid_drafts_so_apply_works() {
    let (mut opened, _dir) = open_stash();
    let mut config = Config::default();
    config.tabs.entry("ritual".into()).or_default().bookmarking = true;
    set_config(&mut opened, Ok(Some(config)), Some(("ritual", 9)));
    opened.click("settings-controller_mode");
    set_setting_text(&mut opened, SettingKey::StashNinjaBookmarkTextColor, "ZZ");
    assert!(opened.shows("settings-apply-disabled"));
    set_config(
        &mut opened,
        Ok(Some(Config::default())),
        Some(("ritual", 9)),
    );
    assert!(!opened.shows("settings-bookmark_text_color"));
    assert!(!opened.shows("settings-apply-disabled"));
}

#[test]
fn poe1_stash_settings_use_their_own_league_and_drop_exalted() {
    let (mut opened, _dir) = open_stash_for(Game::Poe1);
    assert!(opened.shows("settings-league_poe1"));
    assert!(!opened.shows("settings-league"));
    assert!(!opened.shows("settings-show_exalt"));
    set_config(
        &mut opened,
        Ok(Some(Config::new(Game::Poe1))),
        Some(("delve", 18)),
    );
    // 상류 PoE1 프로필은 엑잘 단위가 없다.
    type_into(&mut opened, "stash-profile-1-Unit", "e");
    assert!(opened.shows("stash-profile-1-Unit-invalid"));
    type_into(&mut opened, "stash-profile-1-Unit", "c");
    assert!(opened.shows("stash-profile-1-Unit-valid"));

    let (mut opened, _dir) = open_stash();
    assert!(opened.shows("settings-league"));
    assert!(opened.shows("settings-show_exalt"));
}
