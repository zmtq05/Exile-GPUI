//! 같은 줄을 여러 번 읽은 글자를 알고 있는 보상 이름과 견주어 무엇인지 정한다.
use super::{
    AutocorrectRule, ParsedStack, PriceIndex, RuneBook, WARDING_KO, compact, never_priced,
    normalize, parse_reward_line, spaces,
};
use std::sync::LazyLock;

const INITIALS: [&str; 19] = [
    "ㄱ", "ㄱㄱ", "ㄴ", "ㄷ", "ㄷㄷ", "ㄹ", "ㅁ", "ㅂ", "ㅂㅂ", "ㅅ", "ㅅㅅ", "ㅇ", "ㅈ", "ㅈㅈ",
    "ㅊ", "ㅋ", "ㅌ", "ㅍ", "ㅎ",
];
const VOWELS: [&str; 21] = [
    "ㅏ",
    "ㅏㅣ",
    "ㅑ",
    "ㅑㅣ",
    "ㅓ",
    "ㅓㅣ",
    "ㅕ",
    "ㅕㅣ",
    "ㅗ",
    "ㅗㅏ",
    "ㅗㅏㅣ",
    "ㅗㅣ",
    "ㅛ",
    "ㅜ",
    "ㅜㅓ",
    "ㅜㅓㅣ",
    "ㅜㅣ",
    "ㅠ",
    "ㅡ",
    "ㅡㅣ",
    "ㅣ",
];
const FINALS: [&str; 28] = [
    "", "ㄱ", "ㄱㄱ", "ㄱㅅ", "ㄴ", "ㄴㅈ", "ㄴㅎ", "ㄷ", "ㄹ", "ㄹㄱ", "ㄹㅁ", "ㄹㅂ", "ㄹㅅ",
    "ㄹㅌ", "ㄹㅍ", "ㄹㅎ", "ㅁ", "ㅂ", "ㅂㅅ", "ㅅ", "ㅅㅅ", "ㅇ", "ㅈ", "ㅊ", "ㅋ", "ㅌ", "ㅍ",
    "ㅎ",
];
/// 생김새가 거의 같아 서로 바꿔 읽는 것들. `마`를 `口卜`로, `개`를 `가H`로 읽는다.
const SAME_LOOK: &[&str] = &[
    "ㅣl|1!』」ij]",
    "ㅏ卜hrトy",
    "ㅇ0oq9d",
    "ㅁ口ロ□",
    "ㅅa人入",
    "ㄱ7『「フ",
    "ㄴl",
    "ㄷec",
    "ㄹ2己z",
    "ㅌe",
    "ㅡ一ー",
    "7/",
    "5s",
    "8b",
    "6b",
    "4a",
    "0o",
    "9gq",
];
/// 획 하나가 다른 것들.
const NEAR_LOOK: &[&str] = &[
    "ㄱㅋ",
    "ㄴㄹ",
    "ㄴㄷ",
    "ㄷㅌㄹ",
    "ㅁㅂㅇ",
    "ㅁㅍ",
    "ㅅㅈㅊ",
    "ㅂㅍ",
    "ㅎㅇ",
    "ㅏㅑ",
    "ㅓㅕ",
    "ㅗㅛㅡ",
    "ㅜㅠㅡ",
    "ㅣㅏㅓ",
];
/// 자모 하나가 더 있거나 빠진 벌점. 전혀 다른 자모는 1이다.
const GAP: f32 = 0.7;
/// 읽은 글자 전체가 이만큼 달라도 가장 가까운 이름을 고른다.
const FARTHEST: f32 = 0.35;
/// 두 번째로 가까운 이름과 이만큼도 차이가 없으면 고르지 않는다.
const TIE: f32 = 0.01;
/// 룬형태 조합 보상 목록에 있는 이름은 시세만 있는 이름보다 이만큼 앞선다.
const LISTED: f32 = 0.1;
/// 한 번 읽은 글자만으로 이름을 짐작할 때의 거리와 다음 이름과의 차이.
const CLEAR: f32 = 0.2;
const CLEAR_TIE: f32 = 0.02;

/// 견줄 수 있게 자모로 푼 글자.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Strokes(Vec<u8>);

struct Alphabet {
    /// 자리 번호가 `Strokes`의 값이다. 0은 어느 것과도 닮지 않은 글자다.
    chars: Vec<char>,
    cost: Vec<Vec<f32>>,
}
static ALPHABET: LazyLock<Alphabet> = LazyLock::new(|| {
    let mut chars = vec!['\0'];
    let letters = ('a'..='z').chain('0'..='9').chain('ㄱ'..='ㅣ');
    for c in letters.chain(SAME_LOOK.iter().flat_map(|group| group.chars())) {
        if !chars.contains(&c) {
            chars.push(c);
        }
    }
    let together = |groups: &[&str], a, b| groups.iter().any(|g| g.contains(a) && g.contains(b));
    let cost = |a: char, b: char| {
        if a == '\0' || b == '\0' {
            1.
        } else if a == b {
            0.
        } else if a.is_ascii_digit() && b.is_ascii_digit() {
            // `(10레벨)`과 `(19레벨)`은 다른 보상이다.
            1.4
        } else if together(SAME_LOOK, a, b) {
            0.3
        } else if together(NEAR_LOOK, a, b) {
            0.5
        } else {
            1.
        }
    };
    let cost = chars
        .iter()
        .map(|a| chars.iter().map(|b| cost(*a, *b)).collect())
        .collect();
    Alphabet { chars, cost }
});

impl Strokes {
    pub fn new(text: &str) -> Self {
        let mut strokes = Vec::new();
        let mut push = |c: char| {
            let known = ALPHABET.chars.iter().position(|known| *known == c);
            if known.is_some() || c.is_alphanumeric() {
                strokes.push(known.unwrap_or(0) as u8);
            }
        };
        for c in text.chars() {
            if ('가'..='힣').contains(&c) {
                let n = c as usize - '가' as usize;
                [INITIALS[n / 588], VOWELS[n / 28 % 21], FINALS[n % 28]]
                    .iter()
                    .flat_map(|part| part.chars())
                    .for_each(&mut push);
            } else if c == 'H' {
                "ㅏㅣ".chars().for_each(&mut push);
            } else {
                c.to_lowercase().for_each(&mut push);
            }
        }
        Self(strokes)
    }
    /// 0이면 같고 1이면 닮은 데가 없다.
    fn distance(&self, other: &Self) -> f32 {
        let longest = self.0.len().max(other.0.len());
        if longest == 0 {
            return 0.;
        }
        let mut row: Vec<f32> = (0..=other.0.len()).map(|i| i as f32 * GAP).collect();
        for a in &self.0 {
            let costs = &ALPHABET.cost[usize::from(*a)];
            let mut diagonal = row[0];
            row[0] += GAP;
            for (j, b) in other.0.iter().enumerate() {
                let best = (diagonal + costs[usize::from(*b)])
                    .min(row[j] + GAP)
                    .min(row[j + 1] + GAP);
                diagonal = std::mem::replace(&mut row[j + 1], best);
            }
        }
        row[other.0.len()] / longest as f32
    }
}

/// 읽은 글자와 견줄 보상 이름.
pub(super) struct Candidate {
    pub name: String,
    /// 띄어쓰기와 대소문자를 지운 이름.
    pub key: String,
    pub strokes: Strokes,
    /// 룬형태 조합 보상 목록에 있다.
    pub listed: bool,
}

/// 가까운 순서로 앞의 둘의 거리와 첫째의 이름.
fn nearest(
    candidates: &[Candidate],
    distance: impl Fn(usize, &Candidate) -> f32,
) -> Option<(&str, f32, f32)> {
    let mut best: Option<(&str, f32)> = None;
    let mut second = f32::INFINITY;
    for (i, candidate) in candidates.iter().enumerate() {
        let distance = distance(i, candidate);
        match best {
            Some((_, first)) if distance >= first => second = second.min(distance),
            Some((_, first)) => {
                second = first;
                best = Some((&candidate.name, distance));
            }
            None => best = Some((&candidate.name, distance)),
        }
    }
    best.map(|(name, first)| (name, first, second))
}

/// 한 화면에서 다시 읽힌 획의 후보별 거리. 한 줄을 읽는 여덟 가지 모양만큼만 남긴다.
#[derive(Default)]
pub(super) struct Distances(Vec<(Strokes, Vec<f32>)>);

impl Distances {
    fn measure(&mut self, strokes: &Strokes, candidates: &[Candidate]) -> &[f32] {
        const KEEP: usize = 8;
        let entry = if let Some(i) = self.0.iter().position(|(seen, _)| seen == strokes) {
            self.0.remove(i)
        } else {
            if self.0.len() == KEEP {
                self.0.remove(0);
            }
            let scores = candidates
                .iter()
                .map(|c| strokes.distance(&c.strokes))
                .collect();
            (strokes.clone(), scores)
        };
        self.0.push(entry);
        self.0.last().map_or(&[], |(_, scores)| scores.as_slice())
    }
}

/// 읽은 수량.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Count {
    value: u32,
    /// `a`를 4로 보는 것처럼 짐작한 숫자가 섞였다. 이것만으로는 수량을 정하지 않는다.
    guessed: bool,
}
impl Count {
    fn read(value: u32) -> Self {
        Self {
            value,
            guessed: false,
        }
    }
}

/// 줄 하나를 한 번 읽은 것.
struct Reading {
    count: Option<Count>,
    strokes: Strokes,
    /// 이 글자만으로도 분명한 보상.
    guess: Option<String>,
    /// 시세 유무와 관계없이 정확히 읽은 이름과 원래 표기.
    known: Option<(String, String)>,
}

/// 줄 하나를 여러 번 읽은 것을 모은다.
pub(super) struct Readings<'a> {
    names: RewardNames<'a>,
    distances: &'a mut Distances,
    all: Vec<Reading>,
    /// 수량만 따로 읽은 것.
    counts: Vec<Count>,
    /// 두 번 똑같이 읽힌 수량과 이름.
    settled: Option<(Option<Count>, String)>,
}

/// 보상을 알아보는 데 쓰는 자료.
#[derive(Clone, Copy)]
pub struct RewardNames<'a> {
    /// 룬 그림과 조합표.
    pub runes: &'a RuneBook,
    pub index: &'a PriceIndex,
    /// 사용자의 교정 규칙.
    pub rules: &'a [AutocorrectRule],
}

impl<'a> Readings<'a> {
    pub fn new(names: RewardNames<'a>, distances: &'a mut Distances) -> Self {
        Self {
            names,
            distances,
            all: Vec::new(),
            counts: Vec::new(),
            settled: None,
        }
    }
    /// 더 읽지 않아도 되면 참이다.
    pub fn add(&mut self, text: &str) -> bool {
        let RewardNames { index, rules, .. } = self.names;
        let parsed = parse_reward_line(text, false, rules);
        let (count, name) = match parsed.stack {
            ParsedStack::Count(count) => (Some(Count::read(count)), parsed.item_name),
            ParsedStack::Missing if index.is_known(&parsed.item_name) => (None, parsed.item_name),
            ParsedStack::Missing => split_count(&parsed.corrected),
        };
        let name = if count.is_none() {
            restore_label(name)
        } else {
            name
        };
        let strokes = Strokes::new(&name);
        if strokes.0.len() < 2 {
            self.counts.extend(count);
            return false;
        }
        let normalized = normalize(&name);
        let key = compact(&normalized);
        let exact = index.candidates.iter().find(|c| c.key == key);
        let label = never_priced(&name);
        // `진화의`만 읽혔으면 `상위 진화의 오브`일 수도 있다.
        let holders = index.candidates.iter().filter(|c| c.key.contains(&key));
        if exact.is_none() && !label && !index.known.contains(&key) && holders.take(2).count() == 2
        {
            self.counts.extend(count);
            return false;
        }
        let (guess, known) = if label {
            (Some(spaces(&name)), None)
        } else if exact.is_some_and(|c| !c.listed) && matches!(index.compact.get(&key), Some(None))
        {
            // 공백을 지우면 여러 시세가 겹치므로 원래 표기로 구분한다.
            (None, Some((normalized, spaces(&name))))
        } else if let Some(same) = exact {
            (Some(same.name.clone()), Some((key, same.name.clone())))
        } else if index.known.contains(&key) {
            // 시세가 없는 이름을 비슷한 다른 보상으로 바꾸지 않는다.
            (None, Some((key, spaces(&name))))
        } else {
            let measured = self.distances.measure(&strokes, &index.candidates);
            let guess = nearest(&index.candidates, |i, _| measured[i])
                .filter(|(_, first, second)| *first <= CLEAR && second - first >= CLEAR_TIE)
                .map(|(name, ..)| name.to_owned());
            (guess, None)
        };
        if let Some(name) = &guess
            && self.settled.is_none()
        {
            let agrees = |r: &Reading| r.count == count && r.guess.as_ref() == Some(name);
            // 시세가 없는 보상은 수량이 달라도 표시가 같다.
            if never_priced(name) || self.all.iter().any(agrees) {
                self.settled = Some((count, name.clone()));
            }
        }
        self.all.push(Reading {
            count,
            strokes,
            guess,
            known,
        });
        self.settled.is_some()
    }
    /// 이름은 정해졌어도 수량을 못 읽었으면 수량만 따로 읽어야 한다.
    pub fn needs_count(&self) -> bool {
        match &self.settled {
            Some((count, name)) => count.is_none_or(|c| c.guessed) && !never_priced(name),
            None => !self.all.is_empty(),
        }
    }
    /// 수량을 여러 번 늘어놓은 그림을 읽은 글자. `x`가 있는 그림이면 `x`까지 읽어야 믿는다. `2x`를
    /// `21`로 읽기도 한다.
    pub fn add_count(&mut self, text: &str, has_multiplier: bool) {
        let mut counts: Vec<_> = text
            .split_whitespace()
            .filter_map(|word| {
                if has_multiplier {
                    split_count(word).0
                } else {
                    word.parse().ok().map(Count::read)
                }
            })
            .filter(|count| (1..=99).contains(&count.value))
            .collect();
        // 같은 것을 늘어놓았으므로 서로 다르면 잘못 읽은 것이다.
        counts.dedup();
        if let [count] = counts[..] {
            self.counts.push(count);
        }
    }
    /// `룬`이 빠진 `폭풍 룬`도 다른 아이템의 이름이라 절반 넘게 똑같이 읽혀야 믿는다.
    fn majority_name(all: &[Reading]) -> Option<&str> {
        let names = || all.iter().filter_map(|r| r.known.as_ref());
        names()
            .find(|(key, _)| names().filter(|(k, _)| k == key).count() * 2 > all.len())
            .map(|(_, name)| name.as_str())
    }
    /// 화면에 적힌 대로 쓴 보상. 알아보지 못했으면 `None`이다.
    pub fn reward(&mut self) -> Option<String> {
        let majority = Self::majority_name(&self.all);
        if majority.is_none() {
            let mut exact = self
                .all
                .iter()
                .filter_map(|r| r.known.as_ref().map(|(k, _)| k));
            if let Some(first) = exact.next()
                && exact.any(|k| k != first)
            {
                return None;
            }
        }
        let (settled, mut name) = match (majority, &self.settled) {
            // 두 번 같은 추측이 나왔어도 과반이 정확히 읽은 이름을 우선한다.
            (Some(name), Some((count, same))) if name == same => {
                (count.filter(|c| !c.guessed), name)
            }
            (Some(name), _) => (None, name),
            (None, Some((count, name))) => (count.filter(|c| !c.guessed), name.as_str()),
            (None, None) => {
                if self.all.is_empty() {
                    return None;
                }
                // 같은 획을 여러 번 읽어도 합계에는 원래 읽은 순서대로 매번 더한다.
                let candidates = &self.names.index.candidates;
                let mut sums = vec![0_f32; candidates.len()];
                for reading in &self.all {
                    let measured = self.distances.measure(&reading.strokes, candidates);
                    for (sum, distance) in sums.iter_mut().zip(measured) {
                        *sum += distance;
                    }
                }
                let mean = |i: usize, candidate: &Candidate| {
                    let prior = if candidate.listed { LISTED } else { 0. };
                    sums[i] / self.all.len() as f32 - prior
                };
                let (name, ..) = nearest(candidates, mean)
                    .filter(|(_, first, second)| *first <= FARTHEST && second - first >= TIE)?;
                (None, name)
            }
        };
        // 복원된 동명 룬은 다른 아이템 이름을 지정한 규칙으로만 구분한다.
        if name == WARDING_KO
            && let Some(rule) = self
                .names
                .rules
                .iter()
                .find(|r| r.patterns.iter().any(|p| p == name))
            && self.names.index.is_known(&rule.replacement)
        {
            name = &rule.replacement;
        }
        Some(match settled.map(|c| c.value).or_else(|| self.count()) {
            Some(count) => format!("{count}x {name}"),
            None => name.to_owned(),
        })
    }
    /// 가장 많이 읽힌 수량. 수량만 따로 읽은 것을 조금 더 믿는다.
    fn count(&self) -> Option<u32> {
        let votes = self.all.iter().filter_map(|r| Some((r.count?, 2)));
        let votes: Vec<_> = votes.chain(self.counts.iter().map(|c| (*c, 3))).collect();
        let total = |value: u32| -> u32 {
            let same = votes.iter().filter(|(count, _)| count.value == value);
            same.map(|(_, weight)| weight).sum()
        };
        let mut sure = votes
            .iter()
            .filter(|(c, _)| !c.guessed)
            .map(|(c, _)| c.value);
        let best = sure.clone().max_by_key(|v| total(*v))?;
        let score = total(best);
        sure.all(|v| v == best || total(v) < score).then_some(best)
    }
}

/// `x` 앞에서만 숫자로 보는 글자와, 그것이 짐작인지.
fn digit(c: char) -> Option<(u32, bool)> {
    Some(match c {
        '0'..='9' => (u32::from(c) - u32::from('0'), false),
        'l' | 'I' | '|' | 'i' | 'J' | 'j' | ']' | '[' | '!' => (1, false),
        'o' | 'O' | 'Ö' | 'ö' => (0, false),
        's' | 'S' => (5, false),
        'z' | 'Z' => (2, false),
        // 기울어진 1도 `/`로 읽힌다.
        '/' => (7, true),
        'a' | 'A' => (4, true),
        'L' => (1, true),
        'Q' | 'D' => (0, true),
        'b' => (6, true),
        'B' => (8, true),
        'g' | 'q' => (9, true),
        _ => return None,
    })
}
/// 숫자가 다른 글자로 읽힌 수량까지 떼어 낸다.
fn split_count(text: &str) -> (Option<Count>, String) {
    let chars: Vec<char> = text.trim().chars().collect();
    let mut count = Count::read(0);
    let (mut at, mut digits) = (0, 0);
    while let Some(c) = chars.get(at)
        && digits < 3
    {
        if digits > 0 && matches!(&chars[at..], [']', '(' | '<' | '{' | '〈', ..]) {
            break;
        }
        match digit(*c) {
            Some((value, guessed)) => {
                count.value = count.value * 10 + value;
                count.guessed |= guessed;
                digits += 1;
            }
            None if *c == ' ' => {}
            None => break,
        }
        at += 1;
    }
    let multiplier = match &chars[at..] {
        ['x' | 'X' | '×' | 'Ⅹ' | 'ⅹ' | '*' | '%', ..] => 1,
        [')' | '>' | '}' | ']' | '〉', '(' | '<' | '{' | '〈', ..] => 2,
        [')' | '>' | '(', ..] => 1,
        _ => 0,
    };
    if digits > 0 && multiplier > 0 {
        let name = chars[at + multiplier..].iter().collect();
        return ((1..=99).contains(&count.value).then_some(count), name);
    }
    // `2x`가 한자 한 글자로 뭉쳐 읽히기도 한다. 이름은 한글부터다.
    let hangul = chars.iter().position(|c| ('가'..='힣').contains(c));
    let start = hangul.filter(|at| *at <= 4).unwrap_or(0);
    (None, chars[start..].iter().collect())
}

/// `스칼: 마름쇠`나 `스킬 마름쇠`처럼 종류를 조금 잘못 읽은 젬 보상을 고친다. 젬은 종류만 알면 된다.
fn restore_label(name: String) -> String {
    const LABELS: [&str; 2] = ["스킬", "보조"];
    let hangul = |text: &str| -> String {
        let hangul = text.chars().filter(|c| ('가'..='힣').contains(c));
        hangul.take(2).collect()
    };
    // 콜론이 있는 보상은 젬뿐이라 콜론을 읽었으면 종류가 많이 달라도 된다.
    let (label, gem, farthest) = match name.split_once([':', '：']) {
        Some((label, gem)) => (hangul(label), gem, 0.45),
        None => (hangul(&name), "", CLEAR),
    };
    let label = Strokes::new(&label);
    let distance = |known: &str| label.distance(&Strokes::new(known));
    let known = LABELS
        .into_iter()
        .min_by(|a, b| distance(a).total_cmp(&distance(b)))
        .filter(|known| distance(known) <= farthest);
    match known {
        Some(known) if gem.is_empty() => {
            let gem: String = name.trim_start().chars().skip(2).collect();
            format!("{known}: {}", gem.trim())
        }
        Some(known) => format!("{known}: {}", gem.trim()),
        None => name,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::datapack::Items;

    /// 한 줄을 차례로 읽은 글자와 수량 그림을 읽은 글자로 알아낸 보상.
    fn read(texts: &[&str], counts: &[(&str, bool)]) -> Option<String> {
        let index = PriceIndex::from_items(&Default::default(), &Items::default());
        let runes = RuneBook::default();
        let mut distances = Distances::default();
        let mut readings = Readings::new(
            RewardNames {
                runes: &runes,
                index: &index,
                rules: &[],
            },
            &mut distances,
        );
        for text in texts {
            readings.add(text);
        }
        for (text, has_multiplier) in counts {
            readings.add_count(text, *has_multiplier);
        }
        readings.reward()
    }

    #[test]
    fn letters_split_into_strokes_are_matched_with_the_reward() {
        for (texts, expected) in [
            (
                ["12x口卜석학유동체(10리벨)", "12x마석학유동처K10레벨)"],
                "12x 마석학 유동체 (10레벨)",
            ),
            (["5x하위들군", "5x하위돌른"], "5x 하위 돌 룬"),
            (
                ["3x크라판의회목의른", "3x크라칸의회폭의군"],
                "3x 크라칸의 회복의 룬",
            ),
            // 젬은 이름을 몰라도 종류로 알아본다.
            (["스칼 마름쇠", "스킬 마름쇠"], "스킬: 마름쇠"),
        ] {
            assert_eq!(read(&texts, &[]).as_deref(), Some(expected), "{texts:?}");
        }
    }
    #[test]
    fn a_bracket_in_the_multiplier_is_not_an_extra_digit() {
        for (prefix, quantity) in [("2](", 2), ("]x", 1), ("2]x", 21)] {
            let text = format!("{prefix} 수호 룬");
            assert_eq!(
                read(&[text.as_str(); 2], &[]),
                Some(format!("{quantity}x 수호 룬"))
            );
        }
    }

    #[test]
    fn a_reading_that_fits_several_rewards_or_none_is_not_guessed() {
        for text in [
            "2x 진화의",
            "2x 합금",
            "가 체와이",
            "1x 룬형태 조합 목록",
            "",
        ] {
            assert_eq!(read(&[text; 8], &[]), None, "{text}");
        }
        // 다르게 읽힌 것 중에 온전한 이름이 있으면 그것을 쓴다.
        let texts = ["2x 진화의", "2x상위진화의오브"];
        assert_eq!(read(&texts, &[]).as_deref(), Some("2x 상위 진화의 오브"));
    }

    #[test]
    fn repeated_strokes_share_distances_but_not_votes_between_rows() {
        let index = PriceIndex {
            candidates: ["abcd", "abce"]
                .into_iter()
                .map(|name| Candidate {
                    name: name.into(),
                    key: name.into(),
                    strokes: Strokes::new(name),
                    listed: true,
                })
                .collect(),
            ..PriceIndex::default()
        };
        let names = RewardNames {
            runes: &RuneBook::default(),
            index: &index,
            rules: &[],
        };
        let mut distances = Distances::default();
        let mut first = Readings::new(names, &mut distances);
        for text in ["1x abcf", "3x abcf", "3x abcf"] {
            assert!(!first.add(text));
        }
        assert_eq!(first.reward(), None);
        assert!(!first.add("2x abcd"));
        assert_eq!(first.reward().as_deref(), Some("3x abcd"));
        assert_eq!(distances.0.len(), 2);

        let mut second = Readings::new(names, &mut distances);
        assert!(!second.add("4x abcf"));
        assert_eq!(second.distances.0.len(), 2);
        assert_eq!(second.reward(), None);
        assert!(!second.add("4x abce"));
        assert_eq!(second.reward().as_deref(), Some("4x abce"));
        second.distances.0.clear();
        assert_eq!(second.reward().as_deref(), Some("4x abce"));
    }
    #[test]
    fn tied_counts_leave_the_quantity_unknown() {
        let texts = ["盈대적의룬"; 2];
        let one = ("1 1 1 1", false);
        let seven = ("7x 7x 7x", true);
        for votes in [[one, seven], [seven, one]] {
            assert_eq!(read(&texts, &votes).as_deref(), Some("대적의 룬"));
        }
        let votes = [one, ("1x 1x 1x", true), seven];
        assert_eq!(read(&texts, &votes).as_deref(), Some("1x 대적의 룬"));
        assert_eq!(
            read(&["/x대적의룬"; 2], &[seven, one]).as_deref(),
            Some("7x 대적의 룬")
        );
    }
    #[test]
    fn a_doubtful_count_is_left_out_instead_of_inflating_the_price() {
        let name = "대적의 룬";
        for (texts, counts, expected) in [
            // `12x`가 `1盈`으로 뭉쳤어도 숫자만 따로 읽힌다.
            (["1盈대적의룬"; 2], &[("12 12 12 12", false)][..], "12x "),
            // `x`가 1로 읽힌 `21`은 수량이 아니다.
            (["21대적의룬"; 2], &[("21 21 21", true)], ""),
            // `/`는 7일 수도 기울어진 1일 수도 있다.
            (["/x대적의룬"; 2], &[], ""),
            (["/x대적의룬"; 2], &[("7x 7x 7)(", true)], "7x "),
            // 늘어놓은 것이 서로 다르면 믿지 않는다.
            (["盈대적의룬"; 2], &[("2x 3x 2x", true)], ""),
        ] {
            let expected = format!("{expected}{name}");
            assert_eq!(read(&texts, counts), Some(expected), "{texts:?} {counts:?}");
        }
    }
}
