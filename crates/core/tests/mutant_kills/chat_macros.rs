use std::path::Path;

use exile_core::settings::{Hotkey, Settings};

#[test]
fn only_the_first_travel_group_gets_the_default_shortcut() {
    let source = r#"
        [chat_macros]
        groups = [
            { name = "   ", commands = ["/dnd", "/guild"] },
            { name = "  이동  ", commands = ["/hideout", "/guild"] },
            { name = "길드", commands = ["/guild"] },
        ]
    "#;
    let chat = Settings::parse(Path::new("settings.toml"), source)
        .unwrap()
        .chat_macros;
    assert_eq!(chat.groups[0].title(), "채팅 명령");
    assert_eq!(chat.groups[1].title(), "이동");
    assert_eq!(chat.default_key(0), None);
    assert_eq!(chat.default_key(1), Some(Hotkey::parse("F5").unwrap()));
    assert_eq!(chat.default_key(2), None);
}

#[test]
fn a_saved_menu_can_fill_all_nine_groups_and_all_nine_commands() {
    let read = |groups, commands| {
        let commands = (1..=commands)
            .map(|i| format!("'/test {i}'"))
            .collect::<Vec<_>>()
            .join(",");
        let entries = (1..=groups)
            .map(|i| format!("{{ name = '목록 {i}', commands = [{commands}] }}"))
            .collect::<Vec<_>>()
            .join(",\n");
        Settings::parse(
            Path::new("settings.toml"),
            &format!("[chat_macros]\ngroups = [{entries}]"),
        )
    };

    let chat = read(9, 9).unwrap().chat_macros;
    assert_eq!(chat.groups[8].commands[8], "/test 9");
    assert!(read(10, 1).is_err());
    assert!(read(1, 10).is_err());
}
