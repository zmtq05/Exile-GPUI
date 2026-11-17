use exile_core::http_identity::{IdentityError, user_agent};

#[test]
fn identity_rejects_empty_or_control_character_version() {
    for version in [
        "",
        "  ",
        "1\rInjected",
        "1\nInjected",
        "1\tInjected",
        "1\u{7f}",
    ] {
        assert_eq!(
            user_agent(version),
            Err(IdentityError::InvalidVersion),
            "{version:?}"
        );
    }
}

#[test]
fn identity_contains_only_product_and_version() {
    assert_eq!(user_agent("0.1.0").unwrap(), "Exile-GPUI/0.1.0");
}
