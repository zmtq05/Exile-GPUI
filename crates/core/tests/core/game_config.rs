use std::path::Path;

use exile_core::game::Game;
use exile_core::game_config::{
    GameKey, GameKeys, config_path, dialogue_to_chat, parse_game_keys, with_game_keys,
};
use exile_core::settings::{Hotkey, Hotkeys};

fn key(text: &str) -> Option<Hotkey> {
    Some(Hotkey::parse(text).unwrap())
}

#[test]
fn poe1_reads_portal_and_tree_keys_after_a_bom() {
    let text = "\u{feff}[ACTION_KEYS]\nuse_flask_in_slot1=49\nuse_portal_scroll=66\nopen_passive_skills_panel=80\n[DISPLAY]\nuse_portal_scroll=70\n";
    assert_eq!(
        parse_game_keys(text),
        GameKeys {
            portal: key("B"),
            passive_tree: key("P"),
        }
    );
}

#[test]
fn poe2_picks_the_key_set_of_the_current_input_mode() {
    let text = |mode| {
        format!(
            "\u{feff}[GENERAL]\nuser_input_mode={mode}\n[ACTION_KEYS]\nuse_portal_scroll=0\nopen_passive_skills_panel=80\n[WASD_ACTION_KEYS]\nuse_portal_scroll=66\nopen_passive_skills_panel=79\n"
        )
    };
    assert_eq!(
        parse_game_keys(&text("wasd")),
        GameKeys {
            portal: key("B"),
            passive_tree: key("O"),
        }
    );
    assert_eq!(
        parse_game_keys(&text("click")),
        GameKeys {
            portal: None,
            passive_tree: key("P"),
        },
        "클릭 이동이면 [ACTION_KEYS], 0은 지정 안 함"
    );
}

#[test]
fn an_empty_wasd_section_overrides_action_keys_and_each_setting_keeps_its_precedence() {
    let text = " [general] \n user_input_mode = WASD\n[ACTION_KEYS]\nuse_portal_scroll=66\n";
    assert_eq!(parse_game_keys(text).portal, key("B"));
    let wasd = format!("{text} [wasd_action_keys] \n");
    assert_eq!(parse_game_keys(&wasd), GameKeys::default());
    let duplicate = format!("{wasd} USE_PORTAL_SCROLL = 80 \nuse_portal_scroll=66\n");
    assert_eq!(parse_game_keys(&duplicate).portal, key("P"));
    assert!(dialogue_to_chat(
        "output_all_dialogue_to_chat=false\n OUTPUT_ALL_DIALOGUE_TO_CHAT = TRUE "
    ));
}

#[test]
fn game_values_map_ctrl_and_skip_keys_the_app_cannot_bind() {
    let portal = |value: &str| {
        parse_game_keys(&format!("[ACTION_KEYS]\nuse_portal_scroll={value}\n")).portal
    };
    assert_eq!(portal("84 2"), key("Ctrl+T"));
    assert_eq!(portal("112"), key("F1"));
    assert_eq!(portal("52"), key("4"));
    assert_eq!(portal("36"), key("Home"));
    assert_eq!(portal("219 2"), key("Ctrl+["));
    assert_eq!(portal("103"), key("Num7"));
    assert_eq!(portal("4"), None, "마우스 가운데 버튼");
    assert_eq!(portal("84 1"), None, "확인하지 않은 수정키");
    assert_eq!(portal("x"), None);
    assert_eq!(parse_game_keys("").portal, None);
}

#[test]
fn game_keys_fill_an_empty_portal_key_and_replace_the_tree_key() {
    let keys = GameKeys {
        portal: key("B"),
        passive_tree: key("O"),
    };
    let mut hotkeys = Hotkeys::default();
    let merged = with_game_keys(&hotkeys, keys);
    assert_eq!(merged.portal_reminder, key("B"));
    assert_eq!(merged.game_passive_tree, key("O").unwrap());

    hotkeys.portal_reminder = key("F5");
    let merged = with_game_keys(&hotkeys, GameKeys::default());
    assert_eq!(
        merged.portal_reminder,
        key("F5"),
        "앱에서 정한 포털 키가 먼저"
    );
    assert_eq!(merged.game_passive_tree, key("P").unwrap());
}

#[test]
fn game_keys_clash_detects_portal_and_passive_tree() {
    let keys = GameKeys {
        portal: key("F5"),
        passive_tree: key("F9"),
    };
    let merged = with_game_keys(&Hotkeys::default(), keys);
    assert_eq!(merged.portal_reminder, key("F5"));
    assert_eq!(merged.game_passive_tree, key("F9").unwrap());

    assert_eq!(keys.clash(key("F5")), Some(GameKey::Portal));
    assert_eq!(keys.clash(key("F9")), Some(GameKey::PassiveTree));
    assert_eq!(keys.clash(key("F6")), None);
    assert_eq!(keys.clash(None), None, "빈 매크로 키는 겹치지 않는다");
}

#[test]
fn config_paths_follow_each_game_folder() {
    let docs = Path::new("docs");
    assert_eq!(
        config_path(docs, Game::Poe1),
        Path::new("docs/My Games/Path of Exile/production_Config.ini")
    );
    assert_eq!(
        config_path(docs, Game::Poe2),
        Path::new("docs/My Games/Path of Exile 2/poe2_production_Config.ini")
    );
}

#[test]
fn dialogue_to_chat_is_on_only_when_the_game_says_true() {
    assert!(dialogue_to_chat(
        "\u{feff}[UI]\noutput_all_dialogue_to_chat=true\n"
    ));
    assert!(!dialogue_to_chat(
        "[UI]\noutput_all_dialogue_to_chat=false\n"
    ));
    assert!(
        !dialogue_to_chat("[UI]\nshow_chat=true\n"),
        "값이 없으면 꺼진 것"
    );
}
