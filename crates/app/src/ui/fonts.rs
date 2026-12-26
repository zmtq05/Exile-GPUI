use std::borrow::Cow;

use exile_core::settings::DisplaySettings;
use gpui::App;

use super::theme::{FONT_FAMILY, Theme};

pub(super) const BUNDLED_FAMILY: &str = "Pretendard";

/// 설정을 다시 적용할 때마다 호출하는 install과 달리, 첫 글꼴 조회 전에 한 번만 등록한다.
pub fn register_bundled(cx: &App) -> anyhow::Result<()> {
    cx.text_system().add_fonts(vec![
        Cow::Borrowed(include_bytes!("../../assets/fonts/Pretendard-Regular.otf")),
        Cow::Borrowed(include_bytes!("../../assets/fonts/Pretendard-SemiBold.otf")),
        Cow::Borrowed(include_bytes!("../../assets/fonts/Pretendard-Bold.otf")),
    ])
}

pub fn resolve_theme(ui: &DisplaySettings, installed: &[String]) -> Theme {
    let font_family = if installed
        .iter()
        .any(|font| font.eq_ignore_ascii_case(&ui.font_family))
    {
        ui.font_family.clone().into()
    } else {
        FONT_FAMILY.into()
    };
    Theme::new(font_family, ui)
}

pub(crate) fn install(ui: &DisplaySettings, cx: &mut App) {
    let mut installed = cx.text_system().all_font_names();
    // `all_font_names`는 현재 로캘 이름만 준다(`Malgun Gothic` 대 `맑은 고딕`). 사용자가 다른 지역화
    // 이름으로 적은 설치된 글꼴도 설치된 것으로 본다. 이름은 적은 그대로 쓴다.
    if !installed
        .iter()
        .any(|font| font.eq_ignore_ascii_case(&ui.font_family))
        && exile_platform::fonts::family_installed(&ui.font_family)
    {
        installed.push(ui.font_family.clone());
    }
    cx.set_global(resolve_theme(ui, &installed));
}
