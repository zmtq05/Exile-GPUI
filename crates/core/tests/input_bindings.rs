use exile_core::input::*;
use exile_core::*;

fn fake(h: &Hotkey) -> Result<ResolvedKey, String> {
    let scan = match h.key {
        KeyName::F(3) => 0x3D,
        KeyName::F(4) => 0x3E,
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
