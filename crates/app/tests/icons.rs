use exile_app::ui::{
    icons::{icon, tray_rgba},
    theme,
};
use exile_core::guide::Icon;
use gpui::IntoElement;

#[test]
fn tray_icon_shape() {
    let (rgba, width, height) = tray_rgba();
    assert_eq!((width, height), (32, 32));
    assert_eq!(rgba.len(), 32 * 32 * 4);
    assert_eq!(
        &rgba[(16 * 32 + 16) * 4..(16 * 32 + 16) * 4 + 4],
        &[255, 255, 255, 255]
    );
    for pixel in [0, 31, 31 * 32, 32 * 32 - 1] {
        assert_eq!(rgba[pixel * 4 + 3], 0);
    }
    assert_eq!(
        &rgba[(16 * 32 + 4) * 4..(16 * 32 + 4) * 4 + 4],
        &[255, 204, 102, 255]
    );
}

#[test]
fn all_guide_icons_are_elements_at_scaled_size() {
    for kind in [
        Icon::Waypoint,
        Icon::Portal,
        Icon::Town,
        Icon::Quest,
        Icon::Logout,
        Icon::Trial,
        Icon::Crafting,
        Icon::Dir0,
        Icon::Dir1,
        Icon::Dir2,
        Icon::Dir3,
        Icon::Dir4,
        Icon::Dir5,
        Icon::Dir6,
        Icon::Dir7,
    ] {
        let _ = icon(kind, theme::px(24.0, 1.5), theme::TEXT).into_element();
    }
    assert_eq!(theme::px(24.0, 1.5), gpui::px(16.0));
}
