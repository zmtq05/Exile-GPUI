use std::borrow::Cow;

use percent_encoding::{percent_decode_str, utf8_percent_encode};

use super::PobbinRef;
use crate::url_encoding::ENCODE_SET;

/// Classifies the design's exact pobb.in link shape, without network access.
/// Usernames are literal data. For browser links use [`parse_pobbin_url`].
/// Input must match in full; surrounding whitespace is the caller's concern.
pub fn parse_pobbin(text: &str) -> Option<PobbinRef> {
    let path = text
        .strip_prefix("https://pobb.in/")
        .or_else(|| text.strip_prefix("http://pobb.in/"))?;
    let path = path.strip_suffix('/').unwrap_or(path);
    let mut segments = path.split('/');
    let first = segments.next()?;
    let (user, id) = match (segments.next(), segments.next(), segments.next()) {
        (None, None, None) => (None, first),
        (Some(user), Some(id), None)
            if first == "u" && !user.is_empty() && user != "." && user != ".." =>
        {
            (Some(user), id)
        }
        _ => return None,
    };
    if id.is_empty()
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
    {
        return None;
    }
    Some(PobbinRef {
        user: user.map(str::to_owned),
        id: id.to_owned(),
    })
}

/// Parse an absolute browser link whose username may already be URL-encoded.
/// Validate the host and path before decoding just the username, never the ID.
/// Reject malformed or nested escapes, delimiters and dot segments rather than
/// letting pasted data change how a later URL parser interprets the path.
pub fn parse_pobbin_url(text: &str) -> Option<PobbinRef> {
    let mut reference = parse_pobbin(text)?;
    if let Some(user) = &mut reference.user {
        let decoded = percent_decode_str(user).decode_utf8().ok()?;
        if matches!(decoded.as_ref(), "." | "..")
            || decoded.contains(['/', '\\', '?', '#', '%'])
            || decoded.chars().any(char::is_control)
        {
            return None;
        }
        if let Cow::Owned(decoded) = decoded {
            *user = decoded;
        }
    }
    Some(reference)
}

/// Builds an HTTPS raw URL, treating each reference field as one path segment.
/// In particular, reserved characters in a username never become a query,
/// fragment, or additional path segment; percent signs are encoded literally.
pub fn raw_url(reference: &PobbinRef) -> String {
    const PREFIX: &str = "https://pobb.in/";
    let user_length = reference.user.as_ref().map_or(0, String::len);
    let mut url = String::with_capacity(PREFIX.len() + 3 * (user_length + reference.id.len()) + 7);
    url.push_str(PREFIX);
    if let Some(user) = &reference.user {
        url.push_str("u/");
        push_segment(&mut url, user);
        url.push('/');
    }
    push_segment(&mut url, &reference.id);
    url.push_str("/raw");
    url
}

fn push_segment(url: &mut String, segment: &str) {
    match segment {
        "." => url.push_str("%2E"),
        ".." => url.push_str("%2E%2E"),
        _ => url.extend(utf8_percent_encode(segment, ENCODE_SET)),
    }
}
