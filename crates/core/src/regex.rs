use std::collections::BTreeSet;

use crate::search_strings::MAX_STRING_CHARS;
use crate::{datapack::DataPack, game::Game, ids::GemId};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RegexError {
    #[error("PoE2에서는 상인 젬 정규식을 지원하지 않습니다")]
    UnsupportedGame,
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
    if pack.meta.game != Game::Poe1 {
        return Err(RegexError::UnsupportedGame);
    }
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
        let korean = pack.regex_ko.contains(id).then_some(name.ko.as_str());
        if korean.unwrap_or(&name.en).trim().is_empty() {
            return Err(RegexError::MissingGem(id.clone()));
        }
        entries.push((id, name.en.as_str(), gem.support, korean));
    }
    entries.sort_unstable_by(|(a_id, a, a_support, _), (b_id, b, b_support, _)| {
        a_support
            .cmp(b_support)
            .then_with(|| {
                a.bytes()
                    .map(|c| c.to_ascii_lowercase())
                    .cmp(b.bytes().map(|c| c.to_ascii_lowercase()))
            })
            .then_with(|| a_id.cmp(b_id))
    });

    let mut names = BTreeSet::new();
    anchored_patterns(entries.into_iter().filter_map(|(id, english, _, korean)| {
        if !names.insert(english) {
            return None;
        }
        let mut token = ::regex::escape(korean.unwrap_or(english));
        if korean.is_none() {
            let suffix_start = token.len().saturating_sub(" support".len());
            // Trap.*t also matches Trap and Mine Damage Support.
            let shorten_support = !token.eq_ignore_ascii_case("Trap Support")
                && token
                    .get(suffix_start..)
                    .is_some_and(|suffix| suffix.eq_ignore_ascii_case(" support"));
            if shorten_support {
                token.truncate(suffix_start);
            }
            replace_spaces(&mut token);
            if shorten_support {
                token.push_str(".*t");
            }
        }
        Some((id, token))
    }))
}

pub(crate) fn korean_gem_regex<'a>(
    names: impl IntoIterator<Item = (&'a GemId, &'a str)>,
) -> Result<Vec<String>, RegexError> {
    let mut seen = BTreeSet::new();
    anchored_patterns(names.into_iter().filter_map(|(id, name)| {
        if name.trim().is_empty() || !seen.insert(name) {
            return None;
        }
        let mut token = ::regex::escape(name);
        replace_spaces(&mut token);
        Some((id, token))
    }))
}

fn replace_spaces(token: &mut String) {
    for i in 0..token.len() {
        if token.as_bytes()[i] == b' ' {
            token.replace_range(i..i + 1, ".");
        }
    }
}

fn anchored_patterns<'a>(
    tokens: impl IntoIterator<Item = (&'a GemId, String)>,
) -> Result<Vec<String>, RegexError> {
    let mut patterns = PatternChunks::new(MAX_STRING_CHARS, "^(", ")$");
    for (id, token) in tokens {
        // CF_UNICODETEXT는 첫 NUL에서 끝난다.
        if token.contains('\0') {
            return Err(RegexError::MissingGem(id.clone()));
        }
        if !patterns.try_push(&token) {
            return Err(RegexError::NameTooLong(id.clone()));
        }
    }
    Ok(patterns.finish())
}

pub(crate) struct PatternChunks {
    prefix: &'static str,
    suffix: &'static str,
    limit: usize,
    body_chars: usize,
    current: String,
    patterns: Vec<String>,
}

impl PatternChunks {
    pub(crate) fn new(max_chars: usize, prefix: &'static str, suffix: &'static str) -> Self {
        Self {
            prefix,
            suffix,
            limit: max_chars.saturating_sub(prefix.chars().count() + suffix.chars().count()),
            body_chars: 0,
            current: String::new(),
            patterns: Vec::new(),
        }
    }

    pub(crate) fn try_push(&mut self, group: &str) -> bool {
        let chars = group.chars().count();
        if chars == 0 || chars > self.limit {
            return false;
        }
        if self.body_chars > 0 && self.body_chars + 1 + chars > self.limit {
            self.flush();
        }
        if self.body_chars == 0 {
            self.current.push_str(self.prefix);
        } else {
            self.current.push('|');
            self.body_chars += 1;
        }
        self.current.push_str(group);
        self.body_chars += chars;
        true
    }

    fn flush(&mut self) {
        if self.body_chars > 0 {
            self.current.push_str(self.suffix);
            self.patterns.push(std::mem::take(&mut self.current));
            self.body_chars = 0;
        }
    }

    pub(crate) fn finish(mut self) -> Vec<String> {
        self.flush();
        self.patterns
    }
}
