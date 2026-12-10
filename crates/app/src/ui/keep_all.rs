use gpui::SharedString;

const WORD_JOINER: char = '\u{2060}';

fn is_hangul(ch: char) -> bool {
    matches!(
        ch,
        '\u{1100}'..='\u{11FF}'
            | '\u{3130}'..='\u{318F}'
            | '\u{A960}'..='\u{A97F}'
            | '\u{AC00}'..='\u{D7A3}'
            | '\u{D7B0}'..='\u{D7FF}'
    )
}

/// A vowel or final jamo that composes with the jamo before it into one syllable; a joiner
/// between them would split the syllable.
fn continues_syllable(ch: char) -> bool {
    matches!(ch, '\u{1160}'..='\u{11FF}' | '\u{D7B0}'..='\u{D7FF}')
}

/// Korean text that wraps only at spaces, like CSS `word-break: keep-all`. The line breaker
/// allows a break between any two Hangul syllables; a word joiner forbids it inside a word.
pub fn keep_all(text: &str) -> SharedString {
    let mut out = String::with_capacity(text.len() + text.len() / 2);
    push_keep_all(&mut out, text);
    out.into()
}

/// Appends `text` as [`keep_all`] does, also joining it to the end of `out`.
pub fn push_keep_all(out: &mut String, text: &str) {
    let mut previous = out.chars().next_back();
    for ch in text.chars() {
        if let Some(before) = previous
            && !before.is_whitespace()
            && !ch.is_whitespace()
            && !continues_syllable(ch)
            && (is_hangul(before) || is_hangul(ch))
        {
            out.push(WORD_JOINER);
        }
        out.push(ch);
        previous = Some(ch);
    }
}

#[cfg(test)]
mod tests {
    use super::{keep_all, push_keep_all};

    #[test]
    fn joins_only_inside_words_that_contain_hangul() {
        assert_eq!(
            keep_all("장막의 작업대(덫) a b").as_ref(),
            "장\u{2060}막\u{2060}의 작\u{2060}업\u{2060}대\u{2060}(\u{2060}덫\u{2060}) a b"
        );
        assert_eq!(keep_all("Fire Trap").as_ref(), "Fire Trap");
        let mut joined = String::from("힐록");
        push_keep_all(&mut joined, "과 ");
        push_keep_all(&mut joined, "Act");
        assert_eq!(joined, "힐록\u{2060}과 Act");
    }

    #[test]
    fn decomposed_syllables_stay_whole() {
        // 가각 as conjoining jamo: join only where a new leading consonant starts.
        assert_eq!(
            keep_all("\u{1100}\u{1161}\u{1100}\u{1161}\u{11A8}").as_ref(),
            "\u{1100}\u{1161}\u{2060}\u{1100}\u{1161}\u{11A8}"
        );
    }
}
