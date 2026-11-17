//! Shared HTTP identification policy; this module performs no network operations.

pub const CONTACT: Option<&str> = option_env!("EXILE_GPUI_CONTACT");

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum IdentityError {
    #[error("EXILE_GPUI_CONTACT must contain an owner-approved contact before requesting data")]
    MissingContact,
    #[error("HTTP identity contains an empty, unsafe, or .invalid contact/version")]
    InvalidContact,
}

pub fn user_agent(version: &str, contact: Option<&str>) -> Result<String, IdentityError> {
    let contact = contact.ok_or(IdentityError::MissingContact)?;
    if version.trim().is_empty()
        || contact.trim().is_empty()
        || version.chars().chain(contact.chars()).any(char::is_control)
        || contact
            .as_bytes()
            .windows(8)
            .any(|part| part.eq_ignore_ascii_case(b".invalid"))
    {
        return Err(IdentityError::InvalidContact);
    }
    Ok(format!("Exile-GPUI/{version} ({contact})"))
}
