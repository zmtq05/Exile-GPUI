//! Offline vendor search patterns. The caller's matcher must be case-insensitive.
//! Korean overrides come only from the loaded pack, never repository tools files.

use std::collections::BTreeSet;

use crate::{datapack::DataPack, ids::GemId};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RegexError {
    #[error("정규식 대상 젬이 데이터 팩에 없습니다: {0}")]
    MissingGem(GemId),
    #[error("정규식 대상 젬 이름이 246자를 넘습니다: {0}")]
    NameTooLong(GemId),
}

/// Active gems precede supports; English names sort without ASCII case, then Id.
/// Duplicate Ids and identical English names produce one token. Each anchored
/// pattern is at most 250 Unicode characters (246 in the body, including `|`).
/// No pattern is produced for empty input; names are never truncated.
pub fn vendor_regex(gems: &[GemId], pack: &DataPack) -> Result<Vec<String>, RegexError> {
    let mut ids: Vec<_> = gems.iter().collect();
    ids.sort_unstable();
    ids.dedup();
    let mut entries = Vec::with_capacity(ids.len());
    for id in ids {
        let name = pack
            .names
            .gems
            .get(id)
            .ok_or_else(|| RegexError::MissingGem(id.clone()))?;
        let gem = pack
            .gems
            .get(id)
            .ok_or_else(|| RegexError::MissingGem(id.clone()))?;
        entries.push((id, name, gem.support));
    }
    entries.sort_unstable_by(|(a_id, a, a_support), (b_id, b, b_support)| {
        a_support
            .cmp(b_support)
            .then_with(|| {
                a.en.bytes()
                    .map(|c| c.to_ascii_lowercase())
                    .cmp(b.en.bytes().map(|c| c.to_ascii_lowercase()))
            })
            .then_with(|| a_id.cmp(b_id))
    });

    let mut names = BTreeSet::new();
    let mut patterns = Vec::new();
    let mut body = String::new();
    let mut body_chars = 0;
    for (id, name, _) in entries {
        if !names.insert(name.en.as_str()) {
            continue;
        }
        let korean = pack.regex_ko.contains(id);
        let mut token = ::regex::escape(if korean { &name.ko } else { &name.en });
        if !korean {
            let suffix_start = token.len().saturating_sub(" support".len());
            let support = token
                .get(suffix_start..)
                .is_some_and(|suffix| suffix.eq_ignore_ascii_case(" support"));
            if support {
                token.truncate(suffix_start);
            }
            // Space and dot have the same byte width: preserve escapes in place.
            for i in 0..token.len() {
                if token.as_bytes()[i] == b' ' {
                    token.replace_range(i..i + 1, ".");
                }
            }
            if support {
                token.push_str(".*t");
            }
        }
        let token_chars = token.chars().count();
        if token_chars > 246 {
            return Err(RegexError::NameTooLong(id.clone()));
        }
        if body_chars + usize::from(!body.is_empty()) + token_chars > 246 {
            patterns.push(format!("^({body})$"));
            body.clear();
            body_chars = 0;
        }
        if !body.is_empty() {
            body.push('|');
            body_chars += 1;
        }
        body.push_str(&token);
        body_chars += token_chars;
    }
    if !body.is_empty() {
        patterns.push(format!("^({body})$"));
    }
    Ok(patterns)
}
