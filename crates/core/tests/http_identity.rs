use exile_core::http_identity::{IdentityError, user_agent};

#[test]
fn missing_contact_prevents_network() {
    let calls = std::cell::Cell::new(0);
    let request = |contact| -> Result<(), IdentityError> {
        let _ua = user_agent("0.1.0", contact)?;
        calls.set(calls.get() + 1);
        Ok(())
    };
    assert_eq!(request(None), Err(IdentityError::MissingContact));
    assert_eq!(calls.get(), 0);
}

#[test]
fn identity_rejects_header_injection() {
    for contact in [
        "",
        "  ",
        "test@example.invalid",
        "https://example.invalid/contact",
        "owner@example.org\rX-Evil: yes",
        "owner@example.org\n",
    ] {
        assert_eq!(
            user_agent("0.1.0", Some(contact)),
            Err(IdentityError::InvalidContact),
            "{contact:?}"
        );
    }
    for version in ["", "1\rInjected", "1\nInjected"] {
        assert_eq!(
            user_agent(version, Some("owner@example.org")),
            Err(IdentityError::InvalidContact)
        );
    }
}

#[test]
fn identity_contains_product_version_and_explicit_contact() {
    assert_eq!(
        user_agent("0.1.0", Some("owner@example.org")).unwrap(),
        "Exile-GPUI/0.1.0 (owner@example.org)"
    );
}
