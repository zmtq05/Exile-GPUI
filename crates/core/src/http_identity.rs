//! Shared HTTP identification policy; this module performs no network operations.

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum IdentityError {
    #[error("HTTP identity version is empty or contains a control character")]
    InvalidVersion,
}

pub fn user_agent(version: &str) -> Result<String, IdentityError> {
    if version.trim().is_empty() || version.chars().any(char::is_control) {
        return Err(IdentityError::InvalidVersion);
    }
    Ok(format!("Exile-GPUI/{version}"))
}
