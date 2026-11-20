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
    let mut installed = text.all_font_names();
    // `all_font_names`는 현재 로캘 이름만 준다(`Malgun Gothic` 대 `맑은 고딕`). 사용자가 다른 지역화
    // 이름으로 적은 설치된 글꼴도 설치된 것으로 본다. 이름은 적은 그대로 쓴다.
    if !installed
        .iter()
        .any(|font| font.eq_ignore_ascii_case(&ui.font_family))
        && exile_platform::fonts::family_installed(&ui.font_family)
    {
        installed.push(ui.font_family.clone());
    }
    let theme = resolve_theme(ui, pack_dir, &installed, |bytes| {
        text.add_fonts(vec![bytes.into()]).is_ok()
    });
    cx.set_global(theme);
}
