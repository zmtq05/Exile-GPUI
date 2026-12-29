mod acquire_popup;
mod anoints;
mod calibrate;
mod character_settings;
mod cheatsheets;
mod debug_sections;
mod gem_links;
mod guide_panel;
mod guide_select;
mod icon_cell;
mod icons;
mod item_menu;
#[path = "../../src/ui/leak_check.rs"]
mod leak_check;
mod map_info;
mod map_tracker;
mod menu_widget;
mod notepad;
mod notices;
mod overlay_frame;
mod pob_notes;
mod search_editor;
mod search_menu;
mod settings_window;
mod text_commit;
mod text_input;

/// GPUI 시험 창은 비활성으로 열려 길게 누르기나 포커스 잃음을 처리하지 않는다.
#[allow(clippy::disallowed_methods, reason = "시험 창을 활성 상태로 만든다")]
fn activate_window(cx: &mut gpui::VisualTestContext) {
    cx.update(|window, _| window.activate_window());
}

/// 창 높이를 시험하는 글자 크기와 화면 배율의 모든 조합.
fn font_scale_sweep() -> impl Iterator<Item = (u8, f32)> {
    (10..=24).flat_map(|font| [1., 1.25, 1.5, 2.].map(|scale| (font, scale)))
}
