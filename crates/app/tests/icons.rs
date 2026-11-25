use exile_app::ui::{fonts::resolve_theme, icon_set::IconSet, icons::tray_rgba};
use exile_core::{guide::Icon, settings::Ui};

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
fn missing_asset_does_not_remove_other_icons() {
    let dir = std::env::temp_dir().join(format!("guide-icons-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("icons")).unwrap();
    image::RgbaImage::new(2, 2)
        .save(dir.join("icons/portal.png"))
        .unwrap();
    image::RgbaImage::new(2, 2)
        .save(dir.join("icons/town.png"))
        .unwrap();
    let set = IconSet::load(&dir);
    assert!(set.image(Icon::Portal, gpui::px(26.)).is_some());
    assert!(set.inline(Icon::Logout, gpui::px(26.)).is_some());
    assert!(set.image(Icon::Kill, gpui::px(26.)).is_none());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn installed_game_font_precedes_pack_and_custom_choice_is_independent() {
    let dir = std::env::temp_dir().join(format!("guide-fonts-{}", std::process::id()));
    let path = dir.join("fonts/spoqahansansneo-regular-poe.ttf");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let ui = Ui::default();
    let theme = resolve_theme(&ui, &dir, &[], |_| {
        panic!("missing asset must not register")
    });
    assert_eq!(theme.font_family.as_ref(), "Malgun Gothic");
    std::fs::write(path, b"test font bytes").unwrap();
    let theme = resolve_theme(&ui, &dir, std::slice::from_ref(&ui.font_family), |_| {
        panic!("duplicate registration")
    });
    assert_eq!(theme.font_family.as_ref(), "Spoqa Han Sans Neo");
    let theme = resolve_theme(&ui, &dir, &[], |data| data == b"test font bytes");
    assert_eq!(theme.font_family.as_ref(), "Spoqa Han Sans Neo");
    let theme = resolve_theme(&ui, &dir, &[], |_| false);
    assert_eq!(theme.font_family.as_ref(), "Malgun Gothic");
    let custom = Ui {
        font_family: "Custom".into(),
        font_size: 28,
        ..ui
    };
    let theme = resolve_theme(&custom, &dir, &["Custom".into()], |_| false);
    assert_eq!(theme.font_family.as_ref(), "Custom");
    assert_eq!(theme.px(24., 1.5), gpui::px(32.));
    std::fs::remove_dir_all(dir).unwrap();
}
