use std::path::Path;

use exile_core::{
    chat_macros::{
        ChatGroup, command_available, default_fast_travel_group, fast_travel_icon_destinations,
        fast_travel_icon_path, fast_travel_short, is_travel_menu,
    },
    game::Game,
    settings::Settings,
};

#[test]
fn default_fast_travel_group_preserves_order_and_filters_poe2() {
    let group = default_fast_travel_group();
    assert_eq!(group.name, "빠른 이동");
    assert_eq!(group.short_command(Game::Poe1), Some("/hideout"));
    assert_eq!(group.short_command(Game::Poe2), Some("/hideout"));
    assert_eq!(
        group.menu_commands(Game::Poe1),
        [
            "/kingsmarch",
            "/monastery",
            "/menagerie",
            "/heist",
            "/sanctum",
            "/delve",
            "/guild",
        ]
    );
    assert_eq!(group.menu_commands(Game::Poe2), ["/guild"]);
    assert!(is_travel_menu(&group.menu_commands(Game::Poe1)));
    assert!(is_travel_menu(&group.menu_commands(Game::Poe2)));
}

#[test]
fn group_menu_excludes_short_command_and_checks_travel_icons() {
    let settings = Settings::parse(
        Path::new("settings.toml"),
        r#"[chat_macros]
groups = [
  { name = "인사", key = "F9", commands = ["  /dnd 시작  ", "/afk 잠시, 곧 돌아옴", "/dnd"] },
  { name = "이동", key = "F5", commands = ["/hideout", "/heist", "/guild", "/delve"] },
]
"#,
    )
    .unwrap();
    let custom = &settings.chat_macros.groups[0];
    assert_eq!(custom.short_command(Game::Poe1), Some("/dnd 시작"));
    assert_eq!(
        custom.menu_commands(Game::Poe1),
        ["/afk 잠시, 곧 돌아옴", "/dnd"]
    );
    assert!(!is_travel_menu(&custom.menu_commands(Game::Poe1)));

    let travel = &settings.chat_macros.groups[1];
    assert_eq!(
        travel.menu_commands(Game::Poe1),
        ["/heist", "/guild", "/delve"]
    );
    assert_eq!(travel.menu_commands(Game::Poe2), ["/guild"]);
    assert!(is_travel_menu(&travel.menu_commands(Game::Poe1)));
    assert!(is_travel_menu(&travel.menu_commands(Game::Poe2)));
    assert!(command_available("/exit", Game::Poe2));
    assert!(!command_available("/heist", Game::Poe2));
    assert!(!command_available("\t/heist\t", Game::Poe2));
    assert!(command_available("/guild", Game::Poe2));
    assert!(command_available("/hideout", Game::Poe2));
}

#[test]
fn legacy_travel_tabs_keep_the_first_f5_group_and_icon_keys() {
    let settings = Settings::parse(
        Path::new("settings.toml"),
        r#"[chat_macros]
groups = [
  { name = "첫 이동", commands = ["\t/hideout", "/guild\t", "\t/heist\t"] },
  { name = "다음 이동", commands = ["/hideout"] },
]"#,
    )
    .unwrap();
    let macros = &settings.chat_macros;
    let group = &macros.groups[0];
    assert_eq!(macros.default_key(0), default_fast_travel_group().key);
    assert_eq!(macros.default_key(1), None);
    assert_eq!(group.short_command(Game::Poe1), Some("/hideout"));
    assert_eq!(group.menu_commands(Game::Poe1), ["/guild", "/heist"]);
    assert_eq!(group.menu_commands(Game::Poe2), ["/guild"]);
    assert_eq!(group.commands, ["\t/hideout", "/guild\t", "\t/heist\t"]);
}

#[test]
fn empty_long_press_lists_and_missing_short_command() {
    let settings = Settings::parse(
        Path::new("settings.toml"),
        r#"[chat_macros]
groups = [
  { name = "이동", key = "F5", commands = ["/hideout", "/heist"] },
  { name = "빈 그룹", key = "", commands = [] },
  { name = "단일", key = "F9", commands = ["/dnd"] },
]
"#,
    )
    .unwrap();
    let groups = &settings.chat_macros.groups;
    assert!(groups[0].menu_commands(Game::Poe2).is_empty());
    assert_eq!(groups[1].short_command(Game::Poe1), None);
    assert!(groups[1].menu_commands(Game::Poe1).is_empty());
    assert_eq!(groups[2].short_command(Game::Poe1), Some("/dnd"));
    assert!(groups[2].menu_commands(Game::Poe1).is_empty());
    assert!(!is_travel_menu(&Vec::<String>::new()));

    let poe1_only_first = ChatGroup {
        name: "강탈".into(),
        key: None,
        commands: vec!["/heist".into(), "/guild".into()],
    };
    assert_eq!(poe1_only_first.short_command(Game::Poe2), None);
    assert_eq!(poe1_only_first.menu_commands(Game::Poe2), ["/guild"]);
}

#[test]
fn command_validation_rejects_controls_before_saving() {
    use exile_core::chat_macros::normalize_command;

    for command in [
        "\t/hideout",
        "/dnd\t거래 중",
        "/dnd\u{1b}",
        "/dnd\u{7f}",
        "/dnd\u{80}",
    ] {
        assert!(normalize_command(command).is_err(), "{command:?}");
    }
    assert_eq!(normalize_command("  /dnd 거래 중  "), Ok("/dnd 거래 중"));
}

#[test]
fn nul_is_rejected_in_any_part_of_a_command() {
    for (step, command) in [r"\u0000/dnd", r"/dnd\u0000상태", r"/dnd\u0000 "]
        .into_iter()
        .enumerate()
    {
        let text = format!(
            "[chat_macros]\ngroups = [{{ name = \"그룹\", key = \"F9\", commands = [\"{command}\"] }}]"
        );
        let error = Settings::parse(Path::new("settings.toml"), &text).expect_err("NUL is invalid");
        assert!(error.message.contains("NUL"), "step={step}");
    }
}

#[test]
fn fast_travel_icons_cover_the_short_press_and_each_game_menu() {
    assert_eq!(fast_travel_short(), "/hideout");
    assert_eq!(
        fast_travel_icon_destinations(Game::Poe1).collect::<Vec<_>>(),
        [
            "hideout",
            "kingsmarch",
            "monastery",
            "menagerie",
            "heist",
            "sanctum",
            "delve",
            "guild"
        ]
    );
    assert_eq!(
        fast_travel_icon_destinations(Game::Poe2).collect::<Vec<_>>(),
        ["hideout", "guild"]
    );
    assert_eq!(
        fast_travel_icon_path("/hideout"),
        "icons/travel_hideout.png"
    );
    assert_eq!(fast_travel_icon_path("delve"), "icons/travel_delve.png");
}
