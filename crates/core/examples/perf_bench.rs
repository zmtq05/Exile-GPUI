//! Run with `cargo run -p exile-core --example perf_bench --release`.
//! See `docs/perf-baseline.md` for sample boundaries and optional diagnostics.

use std::alloc::{GlobalAlloc, Layout, System};
use std::collections::BTreeMap;
use std::hint::black_box;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use exile_core::datapack::{DataPack, NameEntry};
use exile_core::detect::Image;
use exile_core::game::Game;
use exile_core::item_text::{self, ItemText};
use exile_core::log::tail::{FileIdentity, MAX_READ, TailState};
use exile_core::log::{parse_line, parse_log_time};
use exile_core::map_info::{self, MapInfoSettings};
use exile_core::pob;
use exile_core::regex::vendor_regex;
use exile_core::rune_ninja::{self, AutocorrectRule, PriceIndex, RewardNames, RuneBook};
use exile_core::search_strings::{Entry, EntryBody, MAX_STRING_CHARS, NumberRange};

const WARMUP: usize = 3;
const REPEATS: usize = 20;
const MINI: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/datapack-mini");
const CODE: &str = include_str!("../tests/fixtures/pob/urlsafe_unpadded.txt");
const XML: &[u8] = include_bytes!("../tests/fixtures/pob/fixed_build.xml");

struct Counter;

#[global_allocator]
static ALLOCATOR: Counter = Counter;

// 프로세스 전체를 세야 DataPack::load가 만든 작업 스레드의 할당도 포함된다.
static COUNTING: AtomicBool = AtomicBool::new(false);
static CALLS: AtomicU64 = AtomicU64::new(0);
static BYTES: AtomicU64 = AtomicU64::new(0);
static REALLOCS: AtomicU64 = AtomicU64::new(0);

fn record(ptr: *mut u8, bytes: usize, resize: bool) -> *mut u8 {
    if COUNTING.load(Ordering::Relaxed) && !ptr.is_null() {
        CALLS.fetch_add(1, Ordering::Relaxed);
        BYTES.fetch_add(bytes as u64, Ordering::Relaxed);
        if resize {
            REALLOCS.fetch_add(1, Ordering::Relaxed);
        }
    }
    ptr
}

// SAFETY: 모든 요청을 같은 System에 그대로 위임한다. 계측은 할당이나 패닉 없는 원자 연산만 한다.
unsafe impl GlobalAlloc for Counter {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: 호출자가 보장한 레이아웃을 그대로 전달한다.
        record(unsafe { System.alloc(layout) }, layout.size(), false)
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: System이 초기화한 메모리를 수정하지 않는다.
        record(unsafe { System.alloc_zeroed(layout) }, layout.size(), false)
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: 이 할당자가 반환한 포인터와 원래 레이아웃이다.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        // SAFETY: System이 만든 포인터와 호출자가 보장한 크기를 그대로 쓴다.
        record(unsafe { System.realloc(ptr, layout, size) }, size, true)
    }
}

fn count<T>(work: impl FnOnce() -> T) -> (T, [u64; 3]) {
    CALLS.store(0, Ordering::Relaxed);
    BYTES.store(0, Ordering::Relaxed);
    REALLOCS.store(0, Ordering::Relaxed);
    COUNTING.store(true, Ordering::SeqCst);
    let output = black_box(work());
    COUNTING.store(false, Ordering::SeqCst);
    let totals = [&CALLS, &BYTES, &REALLOCS].map(|v| v.load(Ordering::Relaxed));
    (output, totals)
}

fn check_counter() {
    // 일반 할당 16 B, 0 초기화 64 B, 재할당 목표 128 B를 각각 한 번 센다.
    let (_, totals) = count(|| {
        let a = black_box(vec![1u8; 16]);
        let mut b = black_box(vec![0u8; 64]);
        b.reserve_exact(64);
        (a, b)
    });
    assert_eq!(totals, [3, 208, 1], "allocator calibration");
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Stats {
    min: u64,
    median: f64,
    p95: u64,
    max: u64,
}

fn stats(mut values: [u64; REPEATS]) -> Stats {
    values.sort_unstable();
    Stats {
        min: values[0],
        median: (values[REPEATS / 2 - 1] as f64 + values[REPEATS / 2] as f64) / 2.,
        p95: values[(REPEATS * 95).div_ceil(100) - 1],
        max: values[REPEATS - 1],
    }
}

#[derive(Default)]
struct Suite {
    raw: bool,
    detail: bool,
    profile: Option<String>,
    ran: usize,
}

impl Suite {
    fn measure<T>(&mut self, name: &str, mut work: impl FnMut() -> T, check: impl Fn(&T)) {
        if self.profile.as_deref().is_some_and(|case| case != name) {
            return;
        }
        self.ran += 1;
        for _ in 0..WARMUP {
            check(&black_box(work()));
        }
        if self.profile.is_some() {
            let start = Instant::now();
            let mut iterations = 0u64;
            while start.elapsed() < Duration::from_secs(5) {
                black_box(work());
                iterations += 1;
            }
            println!("profile\t{name}\t{iterations}");
            return;
        }

        let mut samples = [[0u64; 4]; REPEATS];
        for sample in &mut samples {
            // 계측용 원자 덧셈과 검증, 반환값 해제는 시간 표본에서 제외한다.
            let start = Instant::now();
            let result = black_box(work());
            sample[0] = start.elapsed().as_nanos() as u64;
            check(&result);
            drop(result);

            let (counted, totals) = count(&mut work);
            sample[1..].copy_from_slice(&totals);
            check(&counted);
        }
        if self.raw {
            for (i, [ns, calls, bytes, reallocs]) in samples.iter().enumerate() {
                println!(
                    "sample\t{name}\t{}\t{ns}\t{calls}\t{bytes}\t{reallocs}",
                    i + 1
                );
            }
        }
        let column = |n: usize| stats(samples.map(|s| s[n]));
        let (t, a, b, r) = (column(0), column(1), column(2), column(3));
        println!(
            "{name}\t{:.3}\t{:.3}\t{:.3}\t{:.3}\t{:.1}\t{}\t{:.1}\t{}\t{:.1}",
            t.median / 1e3,
            t.p95 as f64 / 1e3,
            t.min as f64 / 1e3,
            t.max as f64 / 1e3,
            a.median,
            a.p95,
            b.median,
            b.p95,
            r.median
        );
    }
}

fn client_log() -> String {
    let mut block = String::new();
    for message in [
        "Generating level 83 area \"MapWorldsDunes\" with seed 1234",
        ": 사구 지도에 진입했습니다.",
        ": 견본(레인저) 님이 91레벨이 되었습니다.",
        ": 견본 님이 사망했습니다.",
        "네사: 안녕하세요.",
        "# 일반 채팅",
        "Finished loading resources",
        "@ 합성 데이터 ",
    ] {
        block.push_str("2026/01/01 00:00:00 12345 abcd [INFO Client 1] ");
        block.push_str(message);
        block.push_str("\r\n");
    }
    let extra = 1000 - block.len();
    block.insert_str(block.len() - 2, &".".repeat(extra));
    block.repeat(10_000)
}

fn events<'a>(lines: impl Iterator<Item = &'a str>) -> (usize, usize) {
    let mut times = 0;
    let mut events = 0;
    for line in lines {
        times += usize::from(black_box(parse_log_time(line)).is_some());
        events += usize::from(black_box(parse_line(line)).is_some());
    }
    (times, events)
}

fn tail(bytes: &[u8], parse: bool) -> (usize, usize, usize) {
    let file = FileIdentity {
        volume: 1,
        index: 1,
    };
    let mut state = TailState::at_end(file, 0);
    let mut totals = (0, 0, 0);
    for chunk in bytes.chunks(MAX_READ) {
        let batch = state.on_bytes(chunk);
        totals.0 += batch.lines.len();
        if parse {
            let (times, count) = events(batch.lines.iter().map(String::as_str));
            totals.1 += times;
            totals.2 += count;
        }
    }
    assert_eq!(
        state.next_offset(file, bytes.len() as u64),
        bytes.len() as u64
    );
    totals
}

fn log_bench(suite: &mut Suite) {
    let text = client_log();
    assert_eq!(text.len(), 10_000_000);
    suite.measure(
        "client_log",
        || tail(black_box(text.as_bytes()), true),
        |&v| assert_eq!(v, (80_000, 80_000, 50_000)),
    );
    if suite.detail {
        let lines: Vec<_> = text.lines().collect();
        suite.measure(
            "tail_only",
            || tail(black_box(text.as_bytes()), false),
            |&v| assert_eq!(v, (80_000, 0, 0)),
        );
        suite.measure(
            "parse_only",
            || events(black_box(&lines).iter().copied()),
            |&v| assert_eq!(v, (80_000, 50_000)),
        );
    }
}

fn rune_bench(suite: &mut Suite, pack: &DataPack) {
    let mut pack = pack.clone();
    let en = "Greater Jeweller's Orb";
    let ko = "상위 쥬얼러 오브";
    pack.items.uniques.push(NameEntry {
        en: en.into(),
        ko: ko.into(),
    });
    let prices = BTreeMap::from([(en.to_owned(), 166.)]);
    let index = PriceIndex::new(&prices, &pack);
    let runes = RuneBook::default();
    let rules: Vec<_> = rune_ninja::default_autocorrect_entries()
        .iter()
        .map(|s| AutocorrectRule::parse(s).unwrap())
        .collect();
    let names = RewardNames {
        runes: &runes,
        rules: &rules,
        index: &index,
    };
    println!(
        "# rune_ninja listed={} quotes={}",
        rune_ninja::listed_rewards().count(),
        prices.len()
    );
    let noisy = "lx 상위 쥬일러 오브";
    let clean = "lx 상위 쥬얼러 오브";
    assert!(!index.recognizes(noisy, &rules) && index.recognizes(clean, &rules));

    // 720p 컨트롤러 화면의 글자 칸 한 줄. OCR 콜백만 고정해 실제 획 비교와 가격 계산을 거친다.
    let pixels = (0..52)
        .flat_map(|y| {
            (0..200).flat_map(move |x| {
                let ink = (32..45).contains(&y) && x >= 100 && x % 9 < 3;
                [if ink { 20 } else { 185 }; 4]
            })
        })
        .collect();
    let image = Image::new(200, 52, pixels).unwrap();
    let scan = |text: &str| {
        let mut calls = 0;
        let list = rune_ninja::scan_rows(black_box(&image), 720, true, None, names, |_| {
            calls += 1;
            Ok::<_, ()>(black_box(text).to_owned())
        })
        .unwrap();
        (calls, list.rows)
    };
    let price =
        |rows: &[rune_ninja::ScannedRow]| rune_ninja::evaluate_rows(black_box(rows), &index);
    let read_and_price = |text| {
        let (calls, rows) = scan(text);
        (calls, price(&rows))
    };
    let check = |(calls, rows): &(usize, Vec<rune_ninja::PricedRow>)| {
        assert_eq!((*calls, rows.len()), (2, 1));
        assert_eq!(rows[0].parsed.item_name, ko);
        assert_eq!(rows[0].total_price, Some(166.));
    };
    suite.measure("rune_ninja", || read_and_price(noisy), check);
    if suite.detail {
        suite.measure("rune_exact", || read_and_price(clean), check);
        let (calls, rows) = scan(noisy);
        suite.measure("rune_price", || (calls, price(&rows)), check);
    }
}

fn pack_bench(suite: &mut Suite, game: Game, dir: &Path) {
    let load = || DataPack::load(black_box(dir), game).expect("data pack");
    let reference = load();
    let records = |p: &DataPack| (p.names.areas.len(), p.gems.len(), p.items.bases.len());
    let expected = records(&reference);
    assert!(expected.0 > 0 && expected.1 > 0);
    println!(
        "# {} {} areas={} gems={} bases={}",
        game.token(),
        reference.meta.patch,
        expected.0,
        expected.1,
        expected.2
    );
    let patch = reference.meta.patch.clone();
    drop(reference);
    suite.measure("datapack", load, |pack| {
        assert_eq!(pack.meta.patch, patch);
        assert_eq!(records(pack), expected);
    });
    if suite.detail {
        let mut pack = load();
        let (name, gem) = pack
            .names
            .gems
            .values()
            .find_map(|name| pob::gems::resolve(&name.en, &pack).map(|gem| (name.en.clone(), gem)))
            .expect("resolvable gem");
        suite.measure(
            "pack_reindex",
            || {
                // DerefMut이 기존 색인을 해제하고 첫 조회가 새 색인을 만든다.
                black_box(&mut pack.items);
                pob::gems::resolve(black_box(&name), &pack).unwrap()
            },
            |id| assert_eq!(id, &gem),
        );
    }
}

fn search_bench(suite: &mut Suite, pack: &DataPack) {
    let template = r#""아이템 레벨: {n}"|"이동 속도"|"최대 생명력""#;
    let entry = Entry {
        name: "상인".into(),
        when: Vec::new(),
        body: EntryBody::Template {
            template: template.into(),
            n: NumberRange {
                min: 1,
                start: 1,
                max: 100,
            },
        },
    };
    let ids: Vec<_> = pack.gems.keys().cloned().collect();
    assert_eq!(ids.len(), 104);
    let render = || {
        let mut cursor = entry.first();
        let mut bytes = 0;
        loop {
            bytes += black_box(entry.render(cursor).unwrap()).len();
            let Some(next) = entry.wheel(cursor, true) else {
                break;
            };
            cursor = next;
        }
        bytes
    };
    let generate = || vendor_regex(black_box(&ids), pack).unwrap();
    let expected: usize = (1..=100)
        .map(|n| template.replace("{n}", &n.to_string()).len())
        .sum();
    let patterns = generate();
    assert!(
        patterns.len() > 1
            && patterns.iter().all(|s| {
                s.starts_with("^(") && s.ends_with(")$") && s.chars().count() <= MAX_STRING_CHARS
            })
    );
    println!(
        "# search_strings templates=100 gems={} patterns={}",
        ids.len(),
        patterns.len()
    );
    suite.measure(
        "search_strings",
        || (render(), generate()),
        |(bytes, result)| {
            assert_eq!(*bytes, expected);
            assert_eq!(result, &patterns);
        },
    );
    if suite.detail {
        suite.measure("template_only", render, |&n| assert_eq!(n, expected));
        suite.measure("vendor_only", generate, |result| {
            assert_eq!(result, &patterns)
        });
    }
}

fn pob_bench(suite: &mut Suite, pack: &DataPack) {
    let parse = || pob::xml::parse_xml(black_box(XML), pack).unwrap();
    let reference = parse();
    let gems = reference
        .skill_sets
        .iter()
        .flat_map(|set| &set.groups)
        .map(|group| group.gems.len())
        .sum::<usize>();
    assert_eq!(
        (reference.skill_sets.len(), reference.specs.len(), gems),
        (9, 9, 170)
    );
    assert!(reference.warnings.is_empty());
    assert!(pob::decode::decode(CODE).unwrap() == XML);
    let check = |build: &pob::Pob| assert!(*build == reference);
    suite.measure("pob", || pob::parse(black_box(CODE), pack).unwrap(), check);
    if suite.detail {
        suite.measure(
            "decode_only",
            || pob::decode::decode(black_box(CODE)).unwrap(),
            |bytes| assert!(bytes == XML),
        );
        suite.measure("xml_only", parse, check);
    }
}

fn map_clips() -> Vec<String> {
    const HEADER: &str = "아이템 종류: 지도\n아이템 희귀도: 희귀\n견본\n사구 지도\n--------\n지도 등급: 16\n아이템 수량: +72%\n--------\n아이템 레벨: 83\n--------\n";
    let (en, ko): (Vec<_>, Vec<_>) = include_str!("../tests/fixtures/poe1-map-mod-lines.txt")
        .lines()
        .filter(|line| !line.starts_with('#') && !line.is_empty())
        .partition(|line| line.is_ascii());
    assert_eq!((en.len(), ko.len()), (247, 247));
    ko.chunks(6)
        .chain(en.chunks(6))
        .map(|lines| (HEADER.to_owned() + &lines.join("\n")).replace('\n', "\r\n"))
        .collect()
}

fn item_bench(suite: &mut Suite, pack: &DataPack) {
    let clips = map_clips();
    let settings = MapInfoSettings::default();
    let item = |clip: &str| item_text::parse(black_box(clip), pack).unwrap();
    let header = item(&clips[0]);
    assert_eq!(header.class.as_str(), "Map");
    let parse = |preparsed: Option<&ItemText>| {
        let mut counts = (0usize, 0usize, 0usize, 0usize);
        for clip in &clips {
            let parsed;
            let item = match preparsed {
                Some(item) => item,
                None => {
                    parsed = item(clip);
                    &parsed
                }
            };
            let map = black_box(map_info::parse_map(item, black_box(clip), &settings).unwrap());
            counts.0 += usize::from(map.tier == Some(16) && map.quantity == Some(72));
            counts.1 += map.explicit_lines;
            counts.2 += map.mods.len();
            counts.3 += map.unknown_mods.len();
        }
        counts
    };
    // 494줄 중 T17 화폐·지도·실낱 보상은 언어별 9줄씩 명시 속성에서 빠진다.
    let expected = (84, 494 - 2 * 9, 278, 0);
    assert_eq!(parse(Some(&header)), expected);
    println!(
        "# item_map clips={} explicit_lines={} matches={} rules={} slot_bytes={}",
        expected.0,
        expected.1,
        expected.2,
        map_info::rules(Game::Poe1).len(),
        size_of::<Option<map_info::MatchedMod>>()
    );
    let check = |&result: &(usize, usize, usize, usize)| assert_eq!(result, expected);
    suite.measure("item_map", || parse(None), check);
    if suite.detail {
        suite.measure(
            "item_only",
            || {
                clips
                    .iter()
                    .filter(|s| black_box(item(s)).item_level == Some(83))
                    .count()
            },
            |&count| assert_eq!(count, clips.len()),
        );
        suite.measure("map_only", || parse(Some(&header)), check);
    }
}

fn main() {
    check_counter();
    let mut suite = Suite::default();
    let mut external = None;
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--raw") => suite.raw = true,
            Some("--detail") => suite.detail = true,
            Some("--profile") => {
                suite.profile = Some(
                    args.next()
                        .and_then(|s| s.into_string().ok())
                        .expect("--profile CASE"),
                );
                suite.detail = true;
            }
            Some("--pack") => {
                let game = args
                    .next()
                    .and_then(|s| Game::from_token(s.to_str()?))
                    .expect("--pack poe1|poe2 DIR");
                external = Some((game, PathBuf::from(args.next().expect("pack directory"))));
            }
            _ => panic!(
                "usage: perf_bench [--detail] [--raw] [--profile CASE] [--pack poe1|poe2 DIR]"
            ),
        }
    }
    println!(
        "# warmup={WARMUP} repeats={REPEATS} debug_assertions={} parallelism={:?}",
        cfg!(debug_assertions),
        std::thread::available_parallelism()
    );
    if suite.raw {
        println!("# sample\tcase\titeration\tns\tallocations\tbytes\treallocations");
    }
    println!(
        "case\tmedian_us\tp95_us\tmin_us\tmax_us\talloc_med\talloc_p95\tbytes_med\tbytes_p95\trealloc_med"
    );
    if let Some((game, dir)) = external {
        pack_bench(&mut suite, game, &dir);
    } else {
        let pack = DataPack::load(Path::new(MINI), Game::Poe1).unwrap();
        log_bench(&mut suite);
        rune_bench(&mut suite, &pack);
        pack_bench(&mut suite, Game::Poe1, Path::new(MINI));
        search_bench(&mut suite, &pack);
        pob_bench(&mut suite, &pack);
        item_bench(&mut suite, &pack);
    }
    assert!(suite.ran > 0, "unknown profile case");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn median_uses_both_middle_values_and_p95_uses_rank_19() {
        let s = stats(std::array::from_fn(|i| (REPEATS - i) as u64));
        assert_eq!(
            s,
            Stats {
                min: 1,
                median: 10.5,
                p95: 19,
                max: 20
            }
        );
    }

    #[test]
    fn synthetic_log_has_complete_timed_records_across_chunks() {
        let text = client_log();
        assert_eq!(text.len(), 10_000_000);
        assert_eq!(tail(text.as_bytes(), true), (80_000, 80_000, 50_000));
    }
}
