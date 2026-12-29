use std::fmt::Debug;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        assert_ne!(seed, 0, "xorshift64* needs a nonzero seed");
        Self(seed)
    }

    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    pub fn below(&mut self, end: usize) -> usize {
        (self.next() % end as u64) as usize
    }

    pub fn pick<T: Copy>(&mut self, choices: &[T]) -> T {
        choices[self.below(choices.len())]
    }

    pub fn sequence<T>(&mut self, max: usize, mut step: impl FnMut(&mut Self) -> T) -> Vec<T> {
        (0..self.below(max + 1)).map(|_| step(self)).collect()
    }

    /// Relative ticks keep a trace monotonic even after deleting events while shrinking.
    pub fn timeline<T: Copy>(&mut self, max: usize, delay: u32, actions: &[T]) -> Vec<(u32, T)> {
        self.sequence(max, |rng| {
            let delta = match rng.below(6) {
                0 => 0,
                1 => 1,
                2 => delay.saturating_sub(1),
                3 => delay,
                4 => delay.saturating_add(1),
                _ => rng.below(1000) as u32,
            };
            (delta, rng.pick(actions))
        })
    }

    pub fn hangul(&mut self) -> char {
        char::from_u32(0xac00 + self.below(11_172) as u32).unwrap()
    }

    pub fn unicode(&mut self) -> char {
        match self.below(4) {
            0 => self.hangul(),
            1 => self.below(128) as u8 as char,
            2 => self.pick(&[
                '\0',
                '\n',
                '\r',
                '\u{a0}',
                '\u{301}',
                '\u{200d}',
                '\u{feff}',
                '😀',
                'ß',
                '힣',
                'İ',
                '全',
                '\u{fffd}',
                char::MAX,
            ]),
            _ => loop {
                if let Some(c) = char::from_u32(self.below(0x110000) as u32) {
                    return c;
                }
            },
        }
    }

    pub fn poe_text(&mut self, max_tokens: usize) -> String {
        let mut text = String::new();
        for _ in 0..self.below(max_tokens + 1) {
            if self.below(2) == 0 {
                text.push(self.unicode());
            } else {
                text.push_str(self.pick(&[
                    "Rarity: ",
                    "희귀도: ",
                    "아이템 종류: ",
                    "Item Level: ",
                    "Map Tier: ",
                    "지도 등급: ",
                    "Rune",
                    "룬",
                    "생명력",
                    "Spirit",
                    "정신력",
                    "저항",
                    "--------",
                    "\r\n",
                    " ",
                    "0",
                    "1,234",
                    "+20%",
                    "[]",
                    "(implicit)",
                    "^xFF00aa",
                ]));
            }
        }
        text
    }
}

fn case_count() -> usize {
    match std::env::var("PROP_CASES") {
        Err(std::env::VarError::NotPresent) => 256,
        value => value
            .ok()
            .and_then(|s| s.parse().ok())
            .filter(|&n| n > 0)
            .expect("PROP_CASES must be a positive integer"),
    }
}

/// A case has its own stream so changing its length cannot move later cases.
pub fn check(seed: u64, mut property: impl FnMut(&mut Rng)) {
    let mut seeds = Rng::new(seed);
    for case in 1..=case_count() {
        let case_seed = seeds.next();
        if let Err(error) = catch_unwind(AssertUnwindSafe(|| property(&mut Rng::new(case_seed)))) {
            eprintln!("seed={seed:#x}, case_seed={case_seed:#x}, PROP_CASES={case}");
            resume_unwind(error);
        }
    }
}

/// Delete contiguous blocks, finishing when no single element can be removed.
fn shrink<T: Clone>(mut input: Vec<T>, fails: impl Fn(&[T]) -> bool) -> Vec<T> {
    let mut width = input.len();
    while width > 0 {
        let mut start = 0;
        while start < input.len() {
            let mut candidate = input.clone();
            candidate.drain(start..(start + width).min(input.len()));
            if fails(&candidate) {
                input = candidate;
                start = 0;
            } else {
                start += width;
            }
        }
        width /= 2;
    }
    input
}

/// Use byte, char, or event sequences. The property must start from fresh state on replay.
pub fn check_sequence<T: Clone + Debug>(
    seed: u64,
    generate: impl Fn(&mut Rng) -> Vec<T>,
    property: impl Fn(&[T]),
) {
    check(seed, |rng| {
        let input = generate(rng);
        let run = |value: &[T]| catch_unwind(AssertUnwindSafe(|| property(value)));
        if let Err(error) = run(&input) {
            let smaller = shrink(input, |value| run(value).is_err());
            eprintln!("shrunk input = {smaller:?}");
            resume_unwind(error);
        }
    });
}

#[test]
fn xorshift_stream_and_shrinking_are_reproducible() {
    let mut rng = Rng::new(1);
    assert_eq!(rng.next(), 5_180_492_295_206_395_165);
    assert_eq!(rng.next(), 12_380_297_144_915_551_517);
    let fails = |s: &[char]| s.windows(2).any(|p| p == ['힣', '😀']);
    let input = "시작힣😀끝".chars().collect();
    assert_eq!(shrink(input, fails), ['힣', '😀']);
    assert!(shrink(vec![1, 2, 3], |_| true).is_empty());
}
