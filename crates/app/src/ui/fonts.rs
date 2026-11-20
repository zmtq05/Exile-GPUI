//! Select the game default independently of the user's family, without registering a duplicate.
use std::path::Path;

use exile_core::settings::Ui;
use gpui::{App, SharedString};

use super::theme::{FONT_FAMILY, Theme};

const GAME_FONT: &str = "Spoqa Han Sans Neo";
const GAME_TTF: &str = "fonts/spoqahansansneo-regular-poe.ttf";

pub fn resolve_theme(
    ui: &Ui,
    pack_dir: &Path,
    installed: &[String],
    register: impl FnOnce(Vec<u8>) -> bool,
) -> Theme {
    let has = |name: &str| installed.iter().any(|font| font.eq_ignore_ascii_case(name));
    let game_available =
        has(GAME_FONT) || std::fs::read(pack_dir.join(GAME_TTF)).is_ok_and(register);
    let font_family = if !ui.font_family.eq_ignore_ascii_case(GAME_FONT) && has(&ui.font_family) {
        SharedString::from(ui.font_family.clone())
    } else if game_available {
        GAME_FONT.into()
    } else {
        FONT_FAMILY.into()
    };
    Theme {
        font_family,
        font_size: ui.font_size,
    }
}

pub(crate) fn install(ui: &Ui, pack_dir: &Path, cx: &mut App) {
    let text = cx.text_system();
    let theme = resolve_theme(ui, pack_dir, &text.all_font_names(), |bytes| {
        text.add_fonts(vec![bytes.into()]).is_ok()
    });
    cx.set_global(theme);
}
