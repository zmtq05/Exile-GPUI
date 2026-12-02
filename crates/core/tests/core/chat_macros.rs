use std::path::Path;

use exile_core::{
    chat_macros::{custom_menu, custom_short, fast_travel_menu, fast_travel_short},
    game::Game,
    settings::Settings,
};

#[test]
fn fast_travel_preserves_order_and_filters_poe2() {
    let settings = Settings::parse(
        Path::new("settings.toml"),
        "[chat_macros]\nfast_travel = ['heist', 'guild', 'delve']",
    )
    .unwrap();
    assert_eq!(fast_travel_short(), "/hideout");
    assert_eq!(
        fast_travel_menu(&settings.chat_macros, Game::Poe1),
        ["/heist", "/guild", "/delve"]
    );
    assert_eq!(
        fast_travel_menu(&settings.chat_macros, Game::Poe2),
        ["/guild"]
    );
}

#[test]
fn custom_menu_excludes_short_command() {
    let settings = Settings::parse(
        Path::new("settings.toml"),
        "[chat_macros]\ncustom = ['  /dnd 시작  ', '/afk 잠시, 곧 돌아옴', '/dnd']",
    )
    .unwrap();
    assert_eq!(custom_short(&settings.chat_macros), Some("/dnd 시작"));
    assert_eq!(
        custom_menu(&settings.chat_macros),
        ["/afk 잠시, 곧 돌아옴", "/dnd"]
    );
}

#[test]
fn empty_long_press_lists_and_missing_short_command() {
    let settings = Settings::parse(
        Path::new("settings.toml"),
        "[chat_macros]\nfast_travel = ['heist']\ncustom = []",
    )
    .unwrap();
    assert!(fast_travel_menu(&settings.chat_macros, Game::Poe2).is_empty());
    assert_eq!(custom_short(&settings.chat_macros), None);
    assert!(custom_menu(&settings.chat_macros).is_empty());

    let settings = Settings::parse(
        Path::new("settings.toml"),
        "[chat_macros]\nfast_travel = []\ncustom = ['/dnd']",
    )
    .unwrap();
    assert!(fast_travel_menu(&settings.chat_macros, Game::Poe1).is_empty());
    assert_eq!(custom_short(&settings.chat_macros), Some("/dnd"));
    assert!(custom_menu(&settings.chat_macros).is_empty());
}

#[test]
fn nul_is_rejected_in_any_part_of_a_command() {
    for (step, command) in [r"\u0000/dnd", r"/dnd\u0000상태", r"/dnd\u0000 "]
        .into_iter()
        .enumerate()
    {
        let text = format!("[chat_macros]\ncustom = [\"{command}\"]");
        let error = Settings::parse(Path::new("settings.toml"), &text).expect_err("NUL is invalid");
        assert!(error.message.contains("NUL"), "step={step}");
    }
}
