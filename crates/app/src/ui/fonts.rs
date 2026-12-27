use std::borrow::Cow;

use exile_core::settings::DisplaySettings;
use gpui::App;

use super::theme::{FONT_FAMILY, Theme};

pub(super) const BUNDLED_FAMILY: &str = "Pretendard";

// 시스템 글꼴 목록과 달리, 등록한 내장 글꼴은 이 App이 끝날 때까지 유지된다.
struct BundledFontRegistered;

impl gpui::Global for BundledFontRegistered {}

pub fn register_bundled(cx: &mut App) -> anyhow::Result<()> {
    cx.text_system().add_fonts(vec![
        Cow::Borrowed(include_bytes!("../../assets/fonts/Pretendard-Regular.otf")),
        Cow::Borrowed(include_bytes!("../../assets/fonts/Pretendard-SemiBold.otf")),
        Cow::Borrowed(include_bytes!("../../assets/fonts/Pretendard-Bold.otf")),
    ])?;
    cx.set_global(BundledFontRegistered);
    Ok(())
}

pub fn resolve_theme(ui: &DisplaySettings, installed: &[String]) -> Theme {
    let available = installed
        .iter()
        .any(|font| font.eq_ignore_ascii_case(&ui.font_family));
    theme_for_font(ui, available)
}

fn theme_for_font(ui: &DisplaySettings, available: bool) -> Theme {
    let font_family = if available {
        ui.font_family.clone().into()
    } else {
        FONT_FAMILY.into()
    };
    Theme::new(font_family, ui)
}

pub(crate) fn install(ui: &DisplaySettings, cx: &mut App) {
    let family = &ui.font_family;
    // DirectWrite는 다른 로캘의 이름도 찾는다. 조회에 실패하면 GPUI가 가진 목록으로 확인한다.
    let theme = if family == FONT_FAMILY
        || (family.eq_ignore_ascii_case(BUNDLED_FAMILY) && cx.has_global::<BundledFontRegistered>())
        || exile_platform::fonts::family_installed(family)
    {
        theme_for_font(ui, true)
    } else {
        resolve_theme(ui, &cx.text_system().all_font_names())
    };
    cx.set_global(theme);
}
