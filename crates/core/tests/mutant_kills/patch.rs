use exile_core::patch::{PatchError, PatchVersion};

#[test]
fn patch_components_cannot_carry_a_plus_sign() {
    for (version, signed) in [("+3.29", "+3"), ("3.+29", "+29"), ("3.29.+1", "+1")] {
        assert_eq!(
            PatchVersion::parse(version),
            Err(PatchError::NotNumber(signed.into()))
        );
    }
}
