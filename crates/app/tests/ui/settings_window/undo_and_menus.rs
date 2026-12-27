use super::*;

/// 메뉴에 나올 수 있는 항목. 끝의 상태까지 있어야 같은 메뉴다.
fn menu_items(opened: &mut Opened) -> Vec<String> {
    opened.cx.run_until_parked();
    assert!(opened.shows("settings-menu"));
    let mut items: Vec<_> = [
        "rename",
        "duplicate",
        "copy-pob",
        "pin",
        "move-up",
        "move-down",
        "new-character",
        "reset",
        "delete",
    ]
    .into_iter()
    .flat_map(|slug| ["", "-disabled", "-hold"].map(|state| format!("{slug}{state}")))
    .filter_map(|item| {
        let selector: &'static str = format!("settings-menu-{item}").leak();
        Some((opened.cx.debug_bounds(selector)?.top(), item))
    })
    .collect();
    items.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
    close_menu(opened);
    items.into_iter().map(|(_, item)| item).collect()
}

#[test]
fn the_more_button_and_a_right_click_open_the_same_menu() {
    for (section, tab, button, thing, items) in [
        (
            SettingsSection::Guide,
            Some("settings-guide-tab-character"),
            "character-slot-menu",
            "character-slot-1",
            &[
                "rename",
                "duplicate",
                "copy-pob-disabled",
                "new-character-hold",
                "delete-disabled",
            ][..],
        ),
        (
            SettingsSection::MapInfo,
            None,
            "settings-preset-map-menu",
            "settings-preset-map-chip-default",
            &["rename", "duplicate", "reset-disabled", "delete-disabled"],
        ),
        (
            SettingsSection::CheatSheets,
            None,
            "settings-preset-betrayal-menu",
            "settings-preset-betrayal-chip-default",
            &["rename", "duplicate", "reset-disabled", "delete-disabled"],
        ),
        (
            SettingsSection::Memo,
            None,
            "qol-tab-menu",
            "qol-tab-0",
            &["rename", "pin", "delete-hold"],
        ),
        (
            SettingsSection::ChatMacros,
            None,
            "settings-chat-group-1-menu",
            "settings-chat-group-1-name",
            &["move-up", "move-down-disabled", "delete-hold"],
        ),
    ] {
        let (mut opened, _dir, _) = open_pending_on(CHAT_MACRO_SETTINGS, section);
        if let Some(tab) = tab {
            opened.click(tab);
        }
        opened.click(button);
        assert_eq!(menu_items(&mut opened), items, "{button}");
        right_click(&mut opened, thing);
        assert_eq!(menu_items(&mut opened), items, "{thing}");
    }
}

#[test]
fn renaming_a_note_tab_selects_it_and_replaces_its_title() {
    let (mut opened, _dir, _) = open_pending_on(DEFAULT_SETTINGS_TOML, SettingsSection::Memo);
    opened.click("qol-title");
    opened.cx.simulate_input("첫째");
    opened.click("qol-add-tab");
    right_click(&mut opened, "qol-tab-0");
    opened.cx.run_until_parked();
    opened.click("settings-menu-rename");
    opened.cx.run_until_parked();
    opened.cx.simulate_input("바뀜");
    opened.cx.run_until_parked();
    assert!(opened.shows("qol-tab-title:바뀜"));
    assert!(!opened.shows("qol-tab-title:첫째"));
}

#[test]
fn rows_have_no_menu() {
    let (mut opened, _dir, _) = open_pending_on(CHAT_MACRO_SETTINGS, SettingsSection::ChatMacros);
    right_click(&mut opened, "settings-chat-group-0-cmd-0:/hideout");
    opened.cx.run_until_parked();
    assert!(!opened.shows("settings-menu"));
    opened.open_section("advanced");
    right_click(&mut opened, "settings-game_exe_names-0");
    opened.cx.run_until_parked();
    assert!(!opened.shows("settings-menu"));
}

#[test]
fn a_deleted_program_name_returns_unless_it_was_typed_again() {
    let source = "[paths]\ngame_exe_names = ['a.exe', 'b.exe', 'b.exe', 'c.exe']\n";
    let (mut opened, _dir, path) = open_pending_on(source, SettingsSection::Advanced);
    let names = || {
        let text = std::fs::read_to_string(&path).unwrap();
        Settings::parse(&path, &text).unwrap().paths.game_exe_names
    };
    let add = opened.cx.debug_bounds("settings-game_exe_names").unwrap();
    // 같은 이름이 하나 더 남아 있어도 지운 줄은 되돌릴 수 있다.
    opened.click("settings-game_exe_names-1-delete");
    assert_eq!(names(), ["a.exe", "b.exe", "c.exe"]);
    assert!(opened.shows("settings-deleted:b.exe"));
    assert_eq!(
        opened.cx.debug_bounds("settings-game_exe_names").unwrap(),
        add,
        "아래 줄이 움직이지 않는다"
    );
    opened.click("settings-undo");
    assert_eq!(names(), ["a.exe", "b.exe", "b.exe", "c.exe"]);

    opened.click("settings-game_exe_names-0-delete");
    opened.click("settings-game_exe_names");
    opened.cx.simulate_input("other.exe");
    opened.click(EXE_ADD);
    assert!(opened.shows("settings-deleted:a.exe"));
    opened.click("settings-game_exe_names");
    opened.cx.simulate_input("a.exe");
    opened.click(EXE_ADD);
    assert!(!opened.shows("settings-deleted:a.exe"));
    assert_eq!(names(), ["b.exe", "b.exe", "c.exe", "other.exe", "a.exe"]);
}

#[test]
fn a_full_group_does_not_take_a_deleted_command_back() {
    let source = "[chat_macros]\ngroups = [{ name = '가득', commands = ['/1', '/2', '/3', '/4', '/5', '/6', '/7', '/8', '/9'] }]\n";
    let (mut opened, _dir, _) = open_pending_on(source, SettingsSection::ChatMacros);
    opened.click("settings-chat-group-0-cmd-0-delete");
    assert!(opened.shows("settings-deleted:/1"));
    opened.click("settings-chat-group-0-cmd-input");
    opened.cx.simulate_input("/new");
    opened.click("settings-chat-group-0-cmd-add");
    assert!(opened.shows("settings-chat-group-0-cmd-8:/new"));
    assert!(!opened.shows("settings-undo"));
}

#[test]
fn a_deleted_window_row_returns_with_its_values() {
    use exile_core::settings::OverlayKind::{Guide, Lab};

    let mut live = LiveSettings::default();
    live.ui.overlay_font_sizes.set(Guide, Some(20));
    live.ui.overlay_opacities.set(Guide, Some(80));
    live.ui.overlay_opacities.set(Lab, Some(70));
    let (mut opened, _dir) = open(live.clone());
    opened.open_section("windows");
    let below = "settings-window-lab";
    let place = opened.cx.debug_bounds(below).unwrap();
    let row = opened.cx.debug_bounds("settings-window-guide").unwrap();
    opened.click("settings-window-remove-guide");
    assert!(!opened.shows("settings-window-guide"));
    assert_eq!(opened.cx.debug_bounds(below).unwrap(), place);
    assert_eq!(
        opened.cx.debug_bounds("settings-deleted:액트 가이드"),
        Some(row)
    );
    opened.click("settings-undo");
    assert_eq!(opened.changes().last().unwrap().ui, live.ui);
    assert_eq!(opened.cx.debug_bounds("settings-window-guide"), Some(row));

    // 값을 정하지 않은 줄도 되돌린다.
    opened.click("settings-window-add");
    opened.cx.run_until_parked();
    opened.click("settings-menu-add-window-anoints");
    opened.cx.run_until_parked();
    opened.click("settings-window-remove-anoints");
    opened.click("settings-undo");
    assert!(opened.shows("settings-window-anoints"));

    // 지운 창을 다시 넣었으면 되돌릴 것이 없다.
    opened.click("settings-window-remove-guide");
    opened.click("settings-window-add");
    opened.cx.run_until_parked();
    opened.click("settings-menu-add-window-guide");
    opened.cx.run_until_parked();
    assert!(opened.shows("settings-window-opacity-guide:shared:100"));
    assert!(!opened.shows("settings-undo"));
}

#[test]
fn a_menu_ends_the_name_being_typed_so_escape_has_one_layer_to_close() {
    let (mut opened, _dir, _) = open_pending_on("", SettingsSection::MapInfo);
    opened.click("settings-preset-map-new");
    assert!(opened.shows("settings-preset-map-name"));
    right_click(&mut opened, preset_chip("map", "default"));
    opened.cx.run_until_parked();
    assert!(opened.shows("settings-menu"));
    assert!(!opened.shows("settings-preset-map-name"));
    opened.cx.simulate_keystrokes("escape");
    assert!(!opened.shows("settings-menu"));
    assert!(opened.shows("settings-preset-map-chip-p1"));
    assert!(opened.events.borrow().is_empty());
}

#[test]
fn repeated_delete_before_redraw_keeps_the_next_command() {
    let (mut o, _dir, path) = open_pending_on(CHAT_MACRO_SETTINGS, SettingsSection::ChatMacros);
    o.delete_twice_before_redraw("settings-chat-group-0-cmd-0-delete");
    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(saved.chat_macros.groups[0].commands, ["/guild", "/heist"]);
    assert!(o.shows("settings-deleted:/hideout"));
}

#[test]
fn repeated_delete_before_redraw_keeps_identical_executable() {
    let source = "[paths]\ngame_exe_names = ['a.exe', 'a.exe', 'b.exe']\n";
    let (mut o, _dir, path) = open_pending_on(source, SettingsSection::Advanced);
    o.delete_twice_before_redraw("settings-game_exe_names-0-delete");
    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(saved.paths.game_exe_names, ["a.exe", "b.exe"]);
}

#[test]
fn repeated_delete_before_redraw_keeps_the_next_rune_rule() {
    let (mut o, _dir, path) = open_rune_settings();
    o.delete_twice_before_redraw("rune-delete-0");
    let saved = Settings::parse(&path, &std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(
        saved.rune_ninja.autocorrect,
        exile_core::rune_ninja::default_autocorrect_entries()[1..]
    );
}
