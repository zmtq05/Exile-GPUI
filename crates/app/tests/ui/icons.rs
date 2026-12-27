use exile_app::ui::{fonts::resolve_theme, icon_set::IconSet};
use exile_core::{guide::Icon, settings::DisplaySettings};

#[test]
fn missing_asset_does_not_remove_other_icons() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    std::fs::create_dir_all(dir.join("icons")).unwrap();
    image::RgbaImage::new(2, 2)
        .save(dir.join("icons/portal.png"))
        .unwrap();
    image::RgbaImage::new(2, 2)
        .save(dir.join("icons/town.png"))
        .unwrap();
    let set = IconSet::load(dir);
    assert!(set.image(Icon::Portal, gpui::px(26.)).is_some());
    assert!(set.inline(Icon::Logout, gpui::px(26.)).is_some());
    assert!(set.image(Icon::Kill, gpui::px(26.)).is_none());
}

#[test]
fn theme_uses_the_configured_system_font_or_malgun_gothic() {
    let ui = DisplaySettings {
        font_family: "Spoqa Han Sans Neo".into(),
        ..DisplaySettings::default()
    };
    let theme = resolve_theme(&ui, &["spoqa han sans neo".into()]);
    assert_eq!(theme.font_family.as_ref(), "Spoqa Han Sans Neo");
    let theme = resolve_theme(&ui, &[]);
    assert_eq!(theme.font_family.as_ref(), "Malgun Gothic");
    let bundled = DisplaySettings {
        font_family: "Pretendard".into(),
        ..Default::default()
    };
    assert_eq!(
        resolve_theme(&bundled, &[]).font_family.as_str(),
        "Malgun Gothic"
    );
    assert_eq!(
        resolve_theme(&bundled, &["Pretendard".into()])
            .font_family
            .as_str(),
        "Pretendard"
    );
    let custom = DisplaySettings {
        font_family: "Custom".into(),
        font_size: 28,
        ..ui
    };
    let theme = resolve_theme(&custom, &["Custom".into()]);
    assert_eq!(theme.font_family.as_ref(), "Custom");
    assert_eq!(theme.px(24., 1.5), gpui::px(32.));
    let theme = resolve_theme(&custom, &["Spoqa Han Sans Neo".into()]);
    assert_eq!(theme.font_family.as_ref(), "Malgun Gothic");
}

#[test]
fn stash_ninja_units_use_currency_icons_when_the_pack_has_them() {
    use exile_core::stash_ninja::Unit;
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    std::fs::create_dir_all(dir.join("icons")).unwrap();
    for unit in [Unit::Chaos, Unit::Divine] {
        image::RgbaImage::new(2, 2)
            .save(dir.join(unit.icon_path().unwrap()))
            .unwrap();
    }
    let set = IconSet::load(dir);
    assert!(set.currency_in_cell(Unit::Chaos, gpui::px(20.)).is_some());
    assert!(set.currency_in_cell(Unit::Divine, gpui::px(20.)).is_some());
    // 옛 팩에 없는 그림과 변동률은 글자로 대신 적는다.
    for unit in [Unit::Exalted, Unit::Trend] {
        assert!(set.currency_in_cell(unit, gpui::px(20.)).is_none());
        assert!(
            set.currency_in_price(unit, gpui::px(20.), gpui::px(25.))
                .is_none()
        );
    }
}
