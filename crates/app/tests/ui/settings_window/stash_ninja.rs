use super::*;
use exile_core::stash_ninja::{
    Tab, Unit,
    config::{Config, Edit, Field, ProfileText, Scope},
};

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
    opened.cx.run_until_parked_with_frame();
    (opened, dir)
}

fn set_config(
    opened: &mut Opened,
    config: Result<Option<Config>, String>,
    tab: Option<(Tab, i32)>,
) {
    let view = opened.view.clone();
    opened
        .cx
        .update(|_, cx| view.update(cx, |view, cx| view.set_stash_config(config, tab, cx)));
    opened.cx.run_until_parked_with_frame();
}

fn edits(opened: &Opened) -> Vec<Edit> {
    opened
        .events
        .borrow()
        .iter()
        .filter_map(|event| match event {
            SettingsEvent::StashNinja(edit) => Some(edit.clone()),
            SettingsEvent::Calibrate { .. }
            | SettingsEvent::GameKeysRead { .. }
            | SettingsEvent::MapNote(_)
            | SettingsEvent::LoadPriceLeagues
            | SettingsEvent::Close => None,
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
    set_config(&mut opened, Err("읽기 실패".into()), Some((Tab::Ritual, 9)));
    assert!(opened.shows("stash-config-failed"));
    assert!(!opened.shows("stash-gap-plus"));
    assert!(!opened.shows("stash-profile-1-Top"));
}

#[test]
fn stash_tab_buttons_send_edits() {
    let (mut opened, _dir) = open_stash();
    set_config(
        &mut opened,
        Ok(Some(Config::default())),
        Some((Tab::Ritual, 9)),
    );
    assert!(opened.shows("stash-tab:ritual"));
    assert!(opened.shows("stash-gap:9"));
    opened.click("stash-gap-plus");
    opened.click("stash-gap-minus");
    opened.click("stash-gap-reset");
    opened.click("stash-in-folder:false");
    opened.click("stash-bookmarking:false");
    opened.click("stash-use-global:false");
    let tab = || Tab::Ritual;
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
            Edit::Bookmarking(tab()),
            Edit::UseGlobal(true),
        ]
    );
    assert!(
        opened.changes().is_empty(),
        "탭 설정은 저장할 설정이 아니다"
    );
}

fn text(unit: Option<Unit>, top: &str, bot: &str) -> ProfileText {
    ProfileText {
        unit,
        top: top.into(),
        bot: bot.into(),
    }
}

fn type_into(opened: &mut Opened, selector: &'static str, value: &str) {
    opened.click(selector);
    opened.cx.simulate_keystrokes("ctrl-a backspace");
    opened.cx.simulate_input(value);
    opened.cx.run_until_parked_with_frame();
}

#[test]
fn stash_unit_choice_is_sent_with_the_limits() {
    let (mut opened, _dir) = open_stash();
    set_config(
        &mut opened,
        Ok(Some(Config::default())),
        Some((Tab::Ritual, 9)),
    );
    // 기본 프로필 1은 디바인 1 이상이다.
    assert!(opened.shows("stash-unit-1-Divine:true"));
    opened.click("stash-unit-1-Exalted:false");
    assert!(opened.shows("stash-unit-1-Exalted:true"));
    assert!(opened.shows("stash-unit-1-Divine:false"));
    opened.click("stash-unit-1-Exalted:true");
    opened.click("stash-unit-1-Off:false");
    let edit = |unit| Edit::Profile {
        scope: Scope::Tab(Tab::Ritual),
        index: 0,
        text: text(unit, "", "1"),
    };
    assert_eq!(
        edits(&opened),
        [edit(Some(Unit::Exalted)), edit(None)],
        "고른 단위를 다시 눌러도 보내지 않는다"
    );
}

#[test]
fn stash_unit_choice_waits_until_the_range_fits() {
    let (mut opened, _dir) = open_stash();
    set_config(
        &mut opened,
        Ok(Some(Config::default())),
        Some((Tab::Ritual, 9)),
    );
    type_into(&mut opened, "stash-profile-2-Top", "5");
    opened.click("stash-unit-2-Trend:false");
    assert!(opened.shows("stash-unit-2-Trend:true"));
    assert!(edits(&opened).is_empty());
    type_into(&mut opened, "stash-profile-2-Bot", "-5");
    assert_eq!(
        edits(&opened).last(),
        Some(&Edit::Profile {
            scope: Scope::Tab(Tab::Ritual),
            index: 1,
            text: text(Some(Unit::Trend), "5", "-5"),
        })
    );
}

#[test]
fn stash_off_discards_invalid_range_and_disables_profile() {
    let (mut opened, _dir) = open_stash();
    set_config(
        &mut opened,
        Ok(Some(Config::default())),
        Some((Tab::Currency1, 20)),
    );
    type_into(&mut opened, "stash-profile-1-Top", "0");
    assert!(opened.shows("stash-profile-1-Top-invalid"));
    opened.click("stash-unit-1-Off:false");
    assert_eq!(
        edits(&opened),
        [Edit::Profile {
            scope: Scope::Tab(Tab::Currency1),
            index: 0,
            text: text(None, "", "1"),
        }]
    );
    assert!(opened.shows("stash-unit-1-Off:true"));
    assert!(opened.shows("stash-profile-1-Top-valid"));
    assert!(opened.shows("stash-profile-1-Bot-valid"));
}

#[test]
fn stash_off_clears_an_invalid_saved_range() {
    let (mut opened, _dir) = open_stash();
    let mut config = Config {
        use_global: true,
        ..Config::default()
    };
    config.global[0].top = Some(0.);
    set_config(&mut opened, Ok(Some(config)), None);
    assert!(opened.shows("stash-profile-1-Bot-invalid"));
    opened.click("stash-unit-1-Off:false");
    assert_eq!(
        edits(&opened),
        [Edit::Profile {
            scope: Scope::Global,
            index: 0,
            text: text(None, "", ""),
        }]
    );
    assert!(opened.shows("stash-profile-1-Bot-valid"));
    assert!(opened.shows("stash-profile-1-Top-valid"));
}

#[test]
fn stash_profile_range_is_sent_once_it_fits() {
    let (mut opened, _dir) = open_stash();
    set_config(
        &mut opened,
        Ok(Some(Config::default())),
        Some((Tab::Ritual, 9)),
    );
    // 기본 프로필 2는 카오스 10 이상이다. 상한 5는 하한보다 작아 둘 다 빨갛고 보내지 않는다.
    type_into(&mut opened, "stash-profile-2-Top", "5");
    assert!(opened.shows("stash-profile-2-Top-invalid"));
    assert!(opened.shows("stash-profile-2-Bot-invalid"));
    assert!(edits(&opened).is_empty());
    type_into(&mut opened, "stash-profile-2-Top", "20");
    assert!(opened.shows("stash-profile-2-Bot-valid"));
    assert_eq!(
        edits(&opened).last(),
        Some(&Edit::Profile {
            scope: Scope::Tab(Tab::Ritual),
            index: 1,
            text: text(Some(Unit::Chaos), "20", "10"),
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
    set_config(&mut opened, Ok(Some(config)), Some((Tab::Ritual, 9)));
    assert!(opened.shows("stash-use-global:true"));
    type_into(&mut opened, "stash-profile-2-Bot", "3");
    let edit = |unit| Edit::Profile {
        scope: Scope::Global,
        index: 1,
        text: text(unit, "", "3"),
    };
    assert_eq!(edits(&opened).last(), Some(&edit(Some(Unit::Chaos))));

    // 아직 반영 응답이 없어도 끌 때는 방금 보낸 하한 3을 유지한다.
    type_into(&mut opened, "stash-profile-2-Top", "2");
    opened.click("stash-unit-2-Off:false");
    assert_eq!(edits(&opened).last(), Some(&edit(None)));
}

#[test]
fn stash_profile_revert_before_the_reply_is_sent_and_reconciled() {
    let (mut opened, _dir) = open_stash();
    set_config(
        &mut opened,
        Ok(Some(Config::default())),
        Some((Tab::Ritual, 9)),
    );
    let scope = || Scope::Tab(Tab::Ritual);
    let top20 = text(Some(Unit::Chaos), "20", "10");
    let back = text(Some(Unit::Chaos), "", "10");
    // 기본 프로필 2는 카오스 10 이상, 상한 없음. 20으로 올렸다가 반영 전에 비운다.
    type_into(&mut opened, "stash-profile-2-Top", "20");
    type_into(&mut opened, "stash-profile-2-Top", "");
    let sent = |opened: &Opened| -> Vec<ProfileText> {
        edits(opened)
            .into_iter()
            .filter_map(|edit| match edit {
                Edit::Profile {
                    scope: s,
                    index: 1,
                    text,
                } if s == scope() => Some(text),
                Edit::UseGlobal(_)
                | Edit::Gap { .. }
                | Edit::GapReset(_)
                | Edit::Folder(_)
                | Edit::Bookmarking(_)
                | Edit::Profile { .. } => None,
            })
            .collect()
    };
    assert_eq!(
        sent(&opened),
        [top20.clone(), back.clone()],
        "되돌린 입력도 보낸다"
    );

    // 앱이 첫 요청(상한 20)만 반영해 알리면 입력과 다시 맞춘다.
    let mut applied = Config::default();
    applied.tabs.entry(Tab::Ritual).or_default().profiles[1].top = Some(20.);
    set_config(&mut opened, Ok(Some(applied)), Some((Tab::Ritual, 9)));
    assert_eq!(sent(&opened), [top20, back.clone(), back]);
}

#[test]
fn stash_profile_sends_composition_and_reconciles_a_reply() {
    let (mut opened, _dir) = open_stash();
    set_config(
        &mut opened,
        Ok(Some(Config::default())),
        Some((Tab::Ritual, 9)),
    );
    let input = opened.view.read_with(&opened.cx, |view, cx| {
        view.stash_profile_input(1, Field::Top, cx).unwrap().clone()
    });
    opened.click("stash-profile-2-Top");
    input.update_in(&mut opened.cx, |input, window, cx| {
        input.replace_and_mark_text_in_range(None, "15", None, window, cx);
    });
    opened.cx.run_until_parked();
    assert!(input.read_with(&opened.cx, |input, _| input.is_composing()));
    let expected = Edit::Profile {
        scope: Scope::Tab(Tab::Ritual),
        index: 1,
        text: text(Some(Unit::Chaos), "15", "10"),
    };
    assert_eq!(edits(&opened), std::slice::from_ref(&expected));
    let mut applied = Config::default();
    applied.tabs.entry(Tab::Ritual).or_default().profiles[1].top = Some(20.);
    set_config(&mut opened, Ok(Some(applied)), Some((Tab::Ritual, 9)));
    assert_eq!(edits(&opened), [expected.clone(), expected.clone()]);
    input.update_in(&mut opened.cx, |input, window, cx| {
        input.unmark_text(window, cx)
    });
    opened.cx.run_until_parked();
    assert_eq!(edits(&opened), [expected.clone(), expected]);
}

#[test]
fn stash_bookmark_colors_show_once_a_tab_bookmarks() {
    let (mut opened, _dir) = open_stash();
    set_config(
        &mut opened,
        Ok(Some(Config::default())),
        Some((Tab::Ritual, 9)),
    );
    assert!(opened.shows("settings-text_color"));
    assert!(!opened.shows("settings-bookmark_text_color"));
    let mut config = Config::default();
    config.tabs.entry(Tab::Ritual).or_default().bookmarking = true;
    set_config(&mut opened, Ok(Some(config)), Some((Tab::Ritual, 9)));
    assert!(opened.shows("stash-bookmarking:true"));
    assert!(opened.shows("settings-bookmark_text_color"));
    assert!(opened.shows("settings-bookmark_background_color"));
}

fn set_setting_text(opened: &mut Opened, key: SettingKey, text: &str) {
    settings_edit_input(opened, key).update(&mut opened.cx, |input, cx| input.set_text(text, cx));
    opened.cx.run_until_parked_with_frame();
}

#[test]
fn stash_color_reset_returns_to_the_theme() {
    let (mut opened, dir) = open_stash();
    let saved = || {
        let path = dir.path().join("settings.toml");
        Settings::parse(&path, &std::fs::read_to_string(&path).unwrap())
            .unwrap()
            .stash_ninja
            .text_color
    };
    assert!(opened.shows("settings-text_color-value:"));
    set_setting_text(&mut opened, SettingKey::StashNinjaTextColor, "#112233");
    opened.click("settings-text_color");
    opened.cx.simulate_keystrokes("enter");
    opened.settle();
    assert_eq!(saved(), "#112233");
    opened.click("stash-reset-text_color");
    opened.settle();
    assert!(opened.shows("settings-text_color-value:"));
    assert!(!opened.shows("settings-apply-band"));
    assert_eq!(saved(), "");
}

#[test]
fn stash_font_reset_clears_invalid_input_and_hides_the_band() {
    let (mut opened, _dir) = open_stash();
    set_setting_text(&mut opened, SettingKey::StashNinjaFontSize, "7");
    let error = "settings-font_size-error:0 또는 8~48 사이여야 합니다";
    assert!(opened.shows(error));
    assert!(opened.shows("settings-apply-band"));

    opened.click("stash-font-reset");
    assert!(opened.shows("settings-font_size-value:0"));
    assert!(!opened.shows(error));
    assert!(!opened.shows("settings-apply-band"));
    opened.click("settings-font_size-plus");
    assert!(opened.shows("settings-font_size-value:8"));
    assert!(opened.shows("settings-font_size-minus-disabled"));
}

#[test]
fn disabling_stash_prices_drops_invalid_display_drafts() {
    let (mut opened, _dir) = open_stash();
    set_setting_text(&mut opened, SettingKey::StashNinjaFontSize, "49");
    set_setting_text(&mut opened, SettingKey::StashNinjaTextColor, "ZZ");
    assert!(opened.shows("settings-apply-band"));
    opened.click("settings-stash_ninja-enabled");
    assert!(!opened.shows("settings-apply-band"));
    assert_eq!(
        settings_edit_input(&mut opened, SettingKey::StashNinjaTextColor)
            .read_with(&opened.cx, |input, _| input.text().to_owned()),
        exile_core::settings::StashNinjaSettings::default().text_color
    );
}

#[test]
fn hiding_bookmark_colors_drops_their_invalid_drafts() {
    let (mut opened, _dir) = open_stash();
    let mut config = Config::default();
    config.tabs.entry(Tab::Ritual).or_default().bookmarking = true;
    set_config(&mut opened, Ok(Some(config)), Some((Tab::Ritual, 9)));
    set_setting_text(&mut opened, SettingKey::StashNinjaBookmarkTextColor, "ZZ");
    assert!(opened.shows("settings-apply-band"));
    set_config(
        &mut opened,
        Ok(Some(Config::default())),
        Some((Tab::Ritual, 9)),
    );
    assert!(!opened.shows("settings-bookmark_text_color"));
    assert!(!opened.shows("settings-apply-band"));
}

#[test]
fn poe1_stash_settings_use_their_own_league_and_drop_exalted() {
    let (mut opened, _dir) = open_stash_for(Game::Poe1);
    assert!(!opened.shows("settings-league_poe1"));
    assert!(!opened.shows("settings-league"));
    assert!(!opened.shows("settings-show_exalt"));
    set_config(
        &mut opened,
        Ok(Some(Config::new(Game::Poe1))),
        Some((Tab::Delve, 18)),
    );
    // 상류 PoE1 프로필은 엑잘 단위가 없다.
    assert!(opened.shows("stash-unit-1-Chaos:false"));
    assert!(!opened.shows("stash-unit-1-Exalted:false"));
    opened.open_section("general");
    assert!(opened.shows("settings-league_poe1"));
    assert!(!opened.shows("settings-league"));

    let (mut opened, _dir) = open_stash();
    assert!(!opened.shows("settings-league"));
    assert!(opened.shows("settings-show_exalt"));
    opened.open_section("general");
    assert!(opened.shows("settings-league"));
}

#[test]
fn league_dropdown_and_controller_live_under_general_game_and_load_once() {
    use exile_core::rune_ninja::NinjaLeague;

    assert_eq!(SettingKey::PricesLeague.label(Game::Poe2), "리그");
    assert_eq!(SettingKey::PricesLeaguePoe1.label(Game::Poe1), "리그");

    let (mut opened, _dir, path) = open_rune_settings();
    // 탐험 시세와 보관함 시세에는 리그와 컨트롤러 화면이 없다.
    assert!(!opened.shows("settings-league"));
    assert!(!opened.shows("settings-controller_mode"));
    opened.open_section("stash-ninja");
    assert!(!opened.shows("settings-league"));
    assert!(!opened.shows("settings-controller_mode"));

    // 일반 > 게임에 한 번만 나온다.
    opened.open_section("general");
    assert!(opened.shows("settings-league"));
    assert!(opened.shows("settings-controller_mode"));
    assert!(opened.shows("price-league-selected:자동"));

    let controller_before = opened
        .cx
        .debug_bounds("settings-controller_mode")
        .expect("컨트롤러 화면");
    opened.click("settings-league");
    assert!(opened.shows("price-leagues-popup"));
    assert_eq!(
        opened.events.borrow_mut().pop(),
        Some(SettingsEvent::LoadPriceLeagues)
    );
    // 떠 있는 목록은 아래 줄을 밀지 않는다.
    assert_eq!(
        opened.cx.debug_bounds("settings-controller_mode").unwrap(),
        controller_before
    );
    // ESC로 닫고, 받는 동안 다시 열어도 중복 요청하지 않는다.
    opened.cx.simulate_keystrokes("escape");
    opened.cx.run_until_parked_with_frame();
    assert!(!opened.shows("price-leagues-popup"));
    opened.click("settings-league");
    assert!(opened.shows("price-leagues-popup"));
    assert!(opened.events.borrow().is_empty());

    let leagues = [
        ("Fate of the Vaal", "바알의 운명"),
        ("Standard", "스탠다드"),
    ]
    .map(|(name, display)| NinjaLeague {
        name: name.into(),
        display_name: display.into(),
    });
    opened.view.update(&mut opened.cx, |view, cx| {
        view.set_cached_price_leagues(vec![leagues[1].clone()], cx);
    });
    opened.cx.run_until_parked_with_frame();
    assert!(opened.shows("price-league-1"));
    assert!(!opened.shows("price-league-2"));
    assert!(opened.shows("price-leagues-loading"));
    opened.view.update(&mut opened.cx, |view, cx| {
        view.set_price_leagues(leagues.to_vec(), false, cx)
    });
    opened.cx.run_until_parked_with_frame();
    assert!(!opened.shows("price-leagues-loading"));
    assert!(!opened.shows("price-leagues-error"));

    // 바깥 클릭으로 닫고, 이미 받은 뒤 다시 열어도 한 번만 받는다.
    opened.cx.simulate_click(
        gpui::point(gpui::px(5.), gpui::px(5.)),
        Modifiers::default(),
    );
    opened.cx.run_until_parked_with_frame();
    assert!(!opened.shows("price-leagues-popup"));
    opened.click("settings-league");
    assert!(opened.shows("price-leagues-popup"));
    assert!(opened.events.borrow().is_empty());

    // 선택은 두 시세 기능이 함께 쓰는 설정에 저장된다.
    opened.click("price-league-1");
    assert!(!opened.shows("price-leagues-popup"));
    assert!(opened.shows("price-league-selected:바알의 운명"));
    // 첫 칸은 자동이다.
    opened.click("settings-league");
    opened.click("price-league-0");
    assert!(opened.shows("price-league-selected:자동"));
    opened.click("settings-league");
    opened.click("price-league-2");
    assert!(opened.shows("price-league-selected:스탠다드"));
    opened.click("settings-controller_mode");
    opened.settle();

    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(saved.prices.league(Game::Poe2), "Standard");
    assert_eq!(saved.prices.league(Game::Poe1), "");
    assert!(saved.prices.controller_mode);

    // PoE1은 PoE1 리그를 일반 > 게임에 보이고 보관함 시세에서는 숨긴다.
    let (mut poe1, _poe1_dir) = open_stash_for(Game::Poe1);
    assert!(!poe1.shows("settings-league_poe1"));
    assert!(!poe1.shows("settings-controller_mode"));
    poe1.open_section("general");
    assert!(poe1.shows("settings-league_poe1"));
    assert!(!poe1.shows("settings-league"));
    assert!(poe1.shows("settings-controller_mode"));
}

#[test]
fn league_load_failure_keeps_selected_league_and_shows_field_message() {
    let source = "[prices]\nleague = \"Standard\"\n";
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.toml");
    std::fs::write(&path, source).unwrap();
    let mut base = Settings::parse(&path, source).unwrap();
    base.game = Game::Poe2;
    let settings = SettingsStore::new(
        base,
        path.clone(),
        dir.path().join("search_strings.toml"),
        |_| Ok(()),
    );
    let mut opened = open_configured_for_game(settings, SettingsSection::General, Game::Poe2);
    opened
        .cx
        .simulate_resize(gpui::size(gpui::px(780.), gpui::px(620.)));
    opened.cx.run_until_parked_with_frame();

    assert!(opened.shows("price-league-selected:Standard"));
    let controller_before = opened
        .cx
        .debug_bounds("settings-controller_mode")
        .expect("컨트롤러 화면");
    opened.click("settings-league");
    assert_eq!(
        opened.events.borrow_mut().pop(),
        Some(SettingsEvent::LoadPriceLeagues)
    );
    opened.view.update(&mut opened.cx, |view, cx| {
        view.set_price_leagues(Vec::new(), true, cx);
    });
    opened.cx.run_until_parked_with_frame();

    // 불러오기 실패는 선택한 리그를 유지하고 같은 줄 옆에 오류를 보인다.
    assert!(opened.shows("price-league-selected:Standard"));
    let select = opened.cx.debug_bounds("settings-league").unwrap();
    let error = opened
        .cx
        .debug_bounds("price-leagues-error")
        .expect("리그 불러오기 오류");
    assert!(error.right() <= select.left());
    assert!(error.bottom() >= select.top() && error.top() <= select.bottom());
    assert_eq!(
        opened.cx.debug_bounds("settings-controller_mode").unwrap(),
        controller_before
    );
    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(saved.prices.league(Game::Poe2), "Standard");
}

#[test]
fn stash_help_uses_keycaps_for_the_actual_bindings() {
    let (mut o, _dir, _) = open_pending_on(
        "[hotkeys]\nomni = 'Ctrl+Shift+`'\n[stash_ninja]\nenabled = true\n",
        SettingsSection::StashNinja,
    );
    o.cx.simulate_resize(gpui::size(gpui::px(1024.), gpui::px(1152.)));
    set_config(&mut o, Ok(Some(Config::default())), None);
    let hint = o.cx.debug_bounds("stash-tab-none").unwrap();
    for key in ["keycap:Ctrl+Shift:Ctrl", "key-hold:long:`"] {
        let cap = o.cx.debug_bounds(key).expect(key);
        assert!(hint.contains(&cap.center()), "{key}");
    }
    set_config(&mut o, Ok(Some(Config::default())), Some((Tab::Ritual, 9)));
    let target = o.cx.debug_bounds("settings-help-북마크").unwrap().center();
    o.cx.simulate_mouse_move(target, None, Modifiers::default());
    advance(&mut o, 600);
    let tip = o.cx.debug_bounds("settings-hint").unwrap();
    for key in [
        "keycap:Space:Space",
        "keycap:왼쪽 Alt:왼쪽 Alt",
        "keycap:Shift:Shift",
        "keycap:Ctrl:Ctrl",
        "keycap:1:1",
        "keycap:5:5",
    ] {
        let cap = o.cx.debug_bounds(key).expect(key);
        assert!(tip.contains(&cap.center()), "{key}");
    }
}

#[test]
fn stash_open_hints_keep_the_working_key_after_a_failed_save() {
    let (mut o, _dir, path) = open_pending_on(
        "[hotkeys]\nomni = '`'\n[stash_ninja]\nenabled = true\n",
        SettingsSection::Hotkeys,
    );
    std::fs::write(&path, "[broken").unwrap();
    record(&mut o, "settings-omni", "f8");
    o.cx.run_until_parked_with_frame();
    assert!(o.shows("settings-omni-value:F8"));
    assert!(o.shows("settings-apply-error"));
    o.open_section("stash-ninja");
    set_config(&mut o, Ok(Some(Config::default())), None);
    let hint = o.cx.debug_bounds("stash-tab-none").unwrap();
    let key =
        o.cx.debug_bounds("key-hold:long:`")
            .expect("저장 전 스마트키");
    assert!(hint.contains(&key.center()));
    assert!(o.shows("settings-how-to-open:여는 방법: 보관함 고정 칸의 아이템 위에서 ` 길게"));
    assert!(!o.shows("key-hold:long:F8"));
}
