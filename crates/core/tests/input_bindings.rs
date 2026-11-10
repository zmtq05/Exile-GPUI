use exile_core::input::*;
use exile_core::*;

fn fake(h: &Hotkey) -> Result<ResolvedKey, String> {
    let scan = match h.key {
        KeyName::F(2) => 0x3C,
        KeyName::F(3) => 0x3D,
        KeyName::F(4) => 0x3E,
        KeyName::CapsLock => 0x3A,
        KeyName::Esc => 0x01,
        _ => return Err("no".into()),
    };
    Ok(ResolvedKey {
        vk: 0,
        scan,
        extended: false,
        modifiers: h.modifiers.0,
    })
}

#[test]
fn default_table_has_f3_f4() {
    let t = build_tables(&Settings::default(), fake).unwrap();
    let b = t[Mode::Default as usize].get(0x3E, 0).unwrap();
    assert_eq!(
        (b.action, b.consume, b.kind),
        (ActionKey::GuideNext, true, BindingKind::ShortLong)
    );
    assert_eq!(
        t[Mode::Default as usize].get(0x3D, 0).unwrap().action,
        ActionKey::GuidePrev
    );
}

#[test]
fn modifiers_must_match_exactly() {
    let t = build_tables(&Settings::default(), fake).unwrap();
    assert_eq!(t[0].get(0x3E, Modifiers::CTRL), None);
}

#[test]
fn same_combo_twice_is_conflict() {
    let mut s = Settings::default();
    s.hotkeys.guide_prev = Hotkey::parse("F4").unwrap();
    assert!(matches!(
        build_tables(&s, fake),
        Err(BindingError::Conflict {
            first: "guide_prev",
            second: "guide_next"
        })
    ));
}

#[test]
fn extended_index() {
    assert_eq!(
        ResolvedKey {
            vk: 0,
            scan: 0x1D,
            extended: true,
            modifiers: 0
        }
        .index(),
        0x11D
    );
}

#[test]
fn omni_bound_press_release_in_all_tables() {
    let tables = build_tables(&Settings::default(), fake).unwrap();
    for table in &tables {
        assert_eq!(
            table.get(0x3A, 0),
            Some(Binding {
                action: ActionKey::Omni,
                consume: true,
                kind: BindingKind::PressRelease
            })
        );
        assert_eq!(table.get(0x3A, Modifiers::CTRL), None);
    }
}

#[test]
fn universal_bound_only_when_set() {
    let mut settings = Settings::default();
    for table in &build_tables(&settings, fake).unwrap() {
        assert_eq!(table.get(0x3C, 0), None);
    }
    settings.hotkeys.universal = Some(Hotkey::parse("Ctrl+F2").unwrap());
    for table in &build_tables(&settings, fake).unwrap() {
        assert_eq!(
            table.get(0x3C, Modifiers::CTRL),
            Some(Binding {
                action: ActionKey::Universal,
                consume: true,
                kind: BindingKind::PressRelease
            })
        );
        assert_eq!(table.get(0x3C, 0), None);
    }
}

#[test]
fn wheel_table_adds_esc_exit() {
    let tables = build_tables(&Settings::default(), fake).unwrap();
    assert_eq!(tables[Mode::Default as usize].get(0x01, 0), None);
    assert_eq!(tables[Mode::Tree as usize].get(0x01, 0), None);
    assert_eq!(
        tables[Mode::Wheel as usize].get(0x01, 0),
        Some(Binding {
            action: ActionKey::WheelExit,
            consume: true,
            kind: BindingKind::PressRelease
        })
    );
    assert_eq!(
        tables[Mode::Wheel as usize].get(0x01, Modifiers::CTRL),
        None
    );
}

#[test]
fn universal_conflict_with_guide_next_reported() {
    let mut settings = Settings::default();
    settings.hotkeys.universal = Some(Hotkey::parse("F4").unwrap());
    assert!(matches!(
        build_tables(&settings, fake),
        Err(BindingError::Conflict {
            first: "guide_next",
            second: "universal"
        })
    ));
}

#[test]
fn esc_as_universal_conflicts_in_wheel_table() {
    let mut settings = Settings::default();
    settings.hotkeys.universal = Some(Hotkey::parse("Esc").unwrap());
    assert!(matches!(
        build_tables(&settings, fake),
        Err(BindingError::Conflict {
            first: "universal",
            second: "wheel_exit"
        })
    ));
}

#[test]
fn omni_conflict_with_guide_prev_reported() {
    let mut settings = Settings::default();
    settings.hotkeys.omni = Hotkey::parse("F3").unwrap();
    assert!(matches!(
        build_tables(&settings, fake),
        Err(BindingError::Conflict {
            first: "guide_prev",
            second: "omni"
        })
    ));
}
