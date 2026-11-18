use super::PobbinRef;

/// Classifies the design's exact pobb.in link shape, without network access.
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
        (Some(user), Some(id), None) if first == "u" && !user.is_empty() => (Some(user), id),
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
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    for byte in segment.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            url.push(byte as char);
        } else {
            url.push('%');
            url.push(HEX[(byte >> 4) as usize] as char);
            url.push(HEX[(byte & 0x0f) as usize] as char);
        }
    }
}
