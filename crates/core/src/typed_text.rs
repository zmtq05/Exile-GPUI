//! 입력기 없이 받은 글쇠로 한글을 찾는다. 오버레이는 포커스를 받지 않아 Windows 입력기를
//! 쓸 수 없으므로, 훅이 넘긴 글쇠를 두벌식으로 읽는다.

const INITIAL_KEYS: [char; 19] = [
    'r', 'R', 's', 'e', 'E', 'f', 'a', 'q', 'Q', 't', 'T', 'd', 'w', 'W', 'c', 'z', 'x', 'v', 'g',
];
const INITIAL_JAMO: [char; 19] = [
    'ㄱ', 'ㄲ', 'ㄴ', 'ㄷ', 'ㄸ', 'ㄹ', 'ㅁ', 'ㅂ', 'ㅃ', 'ㅅ', 'ㅆ', 'ㅇ', 'ㅈ', 'ㅉ', 'ㅊ', 'ㅋ',
    'ㅌ', 'ㅍ', 'ㅎ',
];
const VOWEL_KEYS: [&str; 21] = [
    "k", "o", "i", "O", "j", "p", "u", "P", "h", "hk", "ho", "hl", "y", "n", "nj", "np", "nl", "b",
    "m", "ml", "l",
];
const FINAL_KEYS: [&str; 28] = [
    "", "r", "R", "rt", "s", "sw", "sg", "e", "f", "fr", "fa", "fq", "ft", "fx", "fv", "fg", "a",
    "q", "qt", "t", "T", "d", "w", "c", "z", "x", "v", "g",
];
const HANGUL_BASE: u32 = 0xAC00;
const HANGUL_LAST: u32 = 0xD7A3;
const VOWEL_JAMO_BASE: u32 = 0x314F;
const MAX_KEYS: usize = 24;

/// 사용자가 친 글쇠. 글자는 영문 자판의 소문자로 두고, Shift로 뜻이 바뀌는 자모만 대문자다.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TypedText(String);

impl TypedText {
    pub fn push(&mut self, key: char) {
        if self.0.len() >= MAX_KEYS || !(key.is_ascii_alphanumeric() || key == ' ') {
            return;
        }
        self.0.push(jamo_key(key));
    }

    pub fn pop(&mut self) {
        self.0.pop();
    }

    pub fn is_blank(&self) -> bool {
        self.0.trim().is_empty()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn latin(&self) -> String {
        self.0.to_ascii_lowercase()
    }

    /// 두벌식으로 조합한 글. 음절이 되지 않는 글쇠는 낱자로 둔다.
    pub fn hangul(&self) -> String {
        compose(&self.0)
    }
}

/// Shift로 뜻이 바뀌는 자모만 대문자로 둔다.
fn jamo_key(key: char) -> char {
    if matches!(key, 'Q' | 'W' | 'E' | 'R' | 'T' | 'O' | 'P') {
        key
    } else {
        key.to_ascii_lowercase()
    }
}

fn compose(keys: &str) -> String {
    let keys: Vec<char> = keys.chars().collect();
    let mut out = String::new();
    let mut at = 0;
    while let Some(&key) = keys.get(at) {
        let vowel = |at: usize| longest(&VOWEL_KEYS, &keys[at.min(keys.len())..]);
        if let Some(initial) = INITIAL_KEYS.iter().position(|&k| k == key) {
            at += 1;
            let Some((medial, len)) = vowel(at) else {
                out.push(INITIAL_JAMO[initial]);
                continue;
            };
            at += len;
            // 뒤에 모음이 오는 자음은 다음 음절의 첫소리다.
            let tail = &keys[at..];
            let (last, len) = [2, 1]
                .into_iter()
                .filter(|&len| len <= tail.len() && vowel(at + len).is_none())
                .find_map(|len| {
                    let index = position(&FINAL_KEYS, &tail[..len])?;
                    Some((index, len))
                })
                .unwrap_or((0, 0));
            at += len;
            let code = HANGUL_BASE + ((initial * 21 + medial) * 28 + last) as u32;
            out.extend(char::from_u32(code));
        } else if let Some((medial, len)) = vowel(at) {
            at += len;
            out.extend(char::from_u32(VOWEL_JAMO_BASE + medial as u32));
        } else {
            at += 1;
            out.push(key);
        }
    }
    out
}

/// 훅이 받은 글쇠로 적는 한 줄. 검색과 달리 읽을 말이 정해져 있지 않아 한/영을 직접 바꾼다.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TypedNote {
    /// 조합이 끝난 글.
    done: String,
    /// 아직 조합하는 한글 글쇠.
    keys: String,
    latin: bool,
}

impl TypedNote {
    /// 앞 공백을 빼도 `max_chars`를 넘기는 글쇠는 버린다.
    pub fn push(&mut self, key: char, max_chars: usize) {
        let mut next = self.clone();
        if !self.latin && key.is_ascii_alphabetic() {
            next.keys.push(jamo_key(key));
        } else {
            next.commit();
            next.done.push(key);
        }
        let text = next.text();
        if text.chars().count() > max_chars {
            if text.trim_start().chars().count() > max_chars {
                return;
            }
            next.done = next.done.trim_start().to_owned();
        }
        *self = next;
    }

    /// 조합하는 중이면 글쇠 하나를, 아니면 글자 하나를 지운다.
    pub fn pop(&mut self) {
        if self.keys.pop().is_none() {
            self.done.pop();
        }
    }

    pub fn switch_language(&mut self) {
        self.commit();
        self.latin = !self.latin;
    }

    pub fn is_latin(&self) -> bool {
        self.latin
    }

    pub fn text(&self) -> String {
        format!("{}{}", self.done, compose(&self.keys))
    }

    fn commit(&mut self) {
        self.done.push_str(&compose(&self.keys));
        self.keys.clear();
    }
}

fn position(table: &[&str], keys: &[char]) -> Option<usize> {
    table
        .iter()
        .position(|entry| entry.chars().eq(keys.iter().copied()))
}

fn longest(table: &[&str], keys: &[char]) -> Option<(usize, usize)> {
    [2, 1]
        .into_iter()
        .filter(|&len| len <= keys.len())
        .find_map(|len| Some((position(table, &keys[..len])?, len)))
}

/// 찾을 글을 글쇠로 풀어 둔 것.
#[derive(Debug)]
pub struct TypedField {
    /// 공백을 빼고 소문자로 바꾼 글.
    text: String,
    /// 음절마다 친 글쇠. 영문은 글쇠와 섞이지 않게 뺀다.
    syllables: Vec<String>,
}

pub(crate) fn normalized_chars(text: &str) -> impl Iterator<Item = char> + '_ {
    text.chars()
        .filter(|ch| !ch.is_whitespace())
        .flat_map(char::to_lowercase)
}

impl TypedField {
    pub fn new(text: &str) -> Self {
        let text: String = normalized_chars(text).collect();
        let syllables = text.chars().map(syllable_keys).collect();
        Self { text, syllables }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// 음절 처음부터 맞춘다. 마지막 음절은 조합하는 중이어도 맞고, 자음만 친 자리는 초성으로
    /// 찾는다. 둘을 섞어 쳐도 된다.
    pub fn matches_hangul(&self, typed: &TypedText) -> bool {
        let query: Vec<char> = typed.0.chars().filter(|key| *key != ' ').collect();
        (0..self.syllables.len()).any(|start| follows(&self.syllables[start..], &query))
    }

    pub fn matches_latin(&self, typed: &TypedText) -> bool {
        let query = typed.latin().replace(' ', "");
        self.text.contains(&query)
            || (self.text.contains(['\'', '’'])
                && self.text.replace(['\'', '’'], "").contains(&query))
    }
}

/// 친 글쇠를 어떻게 읽을지. 한글로 읽어 맞는 글이 없을 때만 영문으로 읽는다.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Reading {
    Hangul,
    Latin,
}

impl Reading {
    pub fn of<'a>(fields: impl Iterator<Item = &'a TypedField> + Clone, typed: &TypedText) -> Self {
        let any = |reading: Self| fields.clone().any(|field| reading.matches(field, typed));
        if !any(Self::Hangul) && any(Self::Latin) {
            Self::Latin
        } else {
            Self::Hangul
        }
    }

    pub fn matches(self, field: &TypedField, typed: &TypedText) -> bool {
        match self {
            Self::Hangul => field.matches_hangul(typed),
            Self::Latin => field.matches_latin(typed),
        }
    }

    /// 검색칸에 보일 글.
    pub fn label(self, typed: &TypedText) -> String {
        match self {
            Self::Hangul => typed.hangul(),
            Self::Latin => typed.latin(),
        }
    }
}

/// 앞부분은 그대로 찾고 마지막 한글만 두벌식 조합 도중의 글쇠까지 맞춘다.
/// 대소문자를 구분하지 않는 검색은 두 문자열을 소문자로 바꿔 넘긴다.
pub fn contains_composed(text: &str, query: &str) -> bool {
    let Some((end, last)) = query.char_indices().next_back() else {
        return true;
    };
    if text.contains(query) {
        return true;
    }
    let parts = if let Some(index) = INITIAL_JAMO.iter().position(|&ch| ch == last) {
        (INITIAL_KEYS[index], "", "")
    } else if let Some(parts) = hangul_parts(last) {
        parts
    } else {
        return false;
    };
    let keys = |(initial, vowel, consonant): (char, &'static str, &'static str)| {
        std::iter::once(initial)
            .chain(vowel.chars())
            .chain(consonant.chars())
    };
    text.char_indices().any(|(start, _)| {
        let Some(tail) = text[start..].strip_prefix(&query[..end]) else {
            return false;
        };
        // 받침이 다음 글자의 첫소리일 수 있다. 두 음절의 글쇠를 이어 읽되 한글이 아니면 멈춘다.
        let mut candidate = tail.chars().take(2).map_while(hangul_parts).flat_map(keys);
        keys(parts).all(|key| candidate.next() == Some(key))
    })
}

fn follows(syllables: &[String], query: &[char]) -> bool {
    let Some(&first) = query.first() else {
        return true;
    };
    let Some((syllable, rest)) = syllables.split_first() else {
        return false;
    };
    let same = syllable
        .chars()
        .zip(query)
        .take_while(|(have, want)| have == *want)
        .count();
    same == query.len()
        || (same == syllable.chars().count() && follows(rest, &query[same..]))
        || (syllable.starts_with(first)
            && INITIAL_KEYS.contains(&first)
            && follows(rest, &query[1..]))
}

fn hangul_parts(ch: char) -> Option<(char, &'static str, &'static str)> {
    let code = u32::from(ch);
    if !(HANGUL_BASE..=HANGUL_LAST).contains(&code) {
        return None;
    }
    let index = (code - HANGUL_BASE) as usize;
    Some((
        INITIAL_KEYS[index / (21 * 28)],
        VOWEL_KEYS[index / 28 % 21],
        FINAL_KEYS[index % 28],
    ))
}

fn syllable_keys(ch: char) -> String {
    if let Some((initial, vowel, consonant)) = hangul_parts(ch) {
        let mut keys = String::from(initial);
        keys.push_str(vowel);
        keys.push_str(consonant);
        keys
    } else if ch.is_ascii_alphabetic() {
        // 어떤 글쇠와도 같지 않은 자리표시.
        "\0".to_owned()
    } else {
        ch.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn composed_search_matches_only_an_unfinished_last_syllable() {
        for (text, query, expected) in [
            ("가그", "각", true),
            ("갑사", "값", true),
            ("과일", "고", true),
            ("땅", "ㄸ", true),
            ("땅", "ㄷ", false),
            ("가r", "각", false),
            ("가ㄱ", "각", false),
            ("가ㄱ", "가ㄱ", true),
            ("가 가그", "가 각", true),
            ("가가가그", "가가각", true),
            ("하늘", "ㅎ", true),
            ("한글", "한ㄱ", true),
            ("한글", "하글", false),
            ("가나다", "각", false),
            ("가G", "각", false),
            ("물리 피해 10%", "피해 10%", true),
            ("피해 10", "피해 10%", false),
            ("피해 10%", "피해10%", false),
            ("abc", "aBc", true),
            ("a", "b", false),
            (
                "abcdefghijklmnopqrstuvwx가그",
                "abcdefghijklmnopqrstuvwx각",
                true,
            ),
            (
                "abcdefghijklmnopqrstuvwx가그",
                "abcdefghijklmnopqrstuvwx나",
                false,
            ),
            ("", "", true),
        ] {
            assert_eq!(
                contains_composed(&text.to_lowercase(), &query.to_lowercase()),
                expected,
                "{text} / {query}"
            );
        }
    }

    fn typed(keys: &str) -> TypedText {
        let mut text = TypedText::default();
        keys.chars().for_each(|key| text.push(key));
        text
    }

    #[test]
    fn keys_compose_like_a_two_set_korean_keyboard() {
        for (keys, text) in [
            ("tnthd", "수송"),
            ("tnt", "숫"),
            ("tt", "ㅅㅅ"),
            ("rkqt", "값"),
            ("rkqtk", "갑사"),
            ("dhk", "와"),
            ("dhl", "외"),
            ("Tkd", "쌍"),
            ("Qkd", "빵"),
            ("ghkvP", "화폐"),
            ("k", "ㅏ"),
            ("wleh 3", "지도 3"),
            // 뜻이 바뀌지 않는 자모는 Shift를 눌러도 같다.
            ("TNSK", "쑤나"),
        ] {
            assert_eq!(typed(keys).hangul(), text, "{keys}");
        }
    }

    #[test]
    fn note_mixes_languages_and_erases_the_word_being_composed_key_by_key() {
        let mut note = TypedNote::default();
        let press = |note: &mut TypedNote, keys: &str| {
            keys.chars().for_each(|key| note.push(key, 12));
        };
        press(&mut note, "vhxkf 2");
        assert_eq!(note.text(), "포탈 2");
        press(&mut note, "GKs");
        assert_eq!(note.text(), "포탈 2한");
        note.pop();
        assert_eq!(note.text(), "포탈 2하");
        note.switch_language();
        assert!(note.is_latin());
        press(&mut note, "T17!");
        assert_eq!(note.text(), "포탈 2하T17!");
        for _ in 0..5 {
            note.pop();
        }
        assert_eq!(note.text(), "포탈 2", "바꾸기 전 글자는 한 글자씩 지운다");
        note.switch_language();
        press(&mut note, "rkskekfkakqktk");
        assert_eq!(note.text(), "포탈 2가나다라마바사", "길이를 넘지 않는다");
        press(&mut note, "rrr");
        assert_eq!(note.text().chars().count(), 12);
    }

    #[test]
    fn hangul_matches_partial_syllables_and_initials_from_a_syllable_start() {
        let field = TypedField::new("수송 | 가구 값 Rin");
        for keys in [
            "tnthd", "tnth", "tnt", "tn", "t", "tt", "thd", "rkr", "rkrn", "rkqt", "rrr", "tth",
            "tthd", "rkrr", "rrnr",
        ] {
            assert!(field.matches_hangul(&typed(keys)), "{keys}");
        }
        // 음절 중간의 글쇠나 영문 글자는 한글 글쇠와 맞지 않는다.
        for keys in ["ntth", "hd", "rin", "tntk", "ttt"] {
            assert!(!field.matches_hangul(&typed(keys)), "{keys}");
        }
        assert!(field.matches_latin(&typed("RIN")));
    }

    #[test]
    fn typing_stops_at_the_limit_and_backspace_removes_one_key() {
        let mut text = typed(&"a".repeat(MAX_KEYS + 5));
        assert_eq!(text.latin().len(), MAX_KEYS);
        text.pop();
        assert_eq!(text.latin().len(), MAX_KEYS - 1);
        assert!(typed("  ").is_blank());
    }
}
