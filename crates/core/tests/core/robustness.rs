//! 사용자가 넣는 입력(아이템 복사 텍스트, 게임 로그 줄, 설정·검색·가이드 파일, 데이터 팩)을
//! 무작위로 망가뜨려 넣어도 파서가 패닉하지 않는지 본다. 결과 값은 검사하지 않는다.

use std::fs;
use std::path::Path;

use exile_core::datapack::DataPack;
use exile_core::game::Game;

use super::xorshift64;

const ROOT: &str = env!("CARGO_MANIFEST_DIR");
const MINI_PACK_FILES: [&str; 6] = [
    "meta.json",
    "game/quest_rewards.json",
    "game/gems.json",
    "game/regex_ko.json",
    "game/names.json",
    "vendor/vendor_rewards.ko.json",
];
const ITEM_PIECES: [&str; 22] = [
    "--------\n",
    "아이템 등급: ",
    "희귀도: ",
    "Rarity: ",
    "레벨: ",
    "Item Level: ",
    "Sockets: R-G-B ",
    "Stack Size: 1/10\n",
    "{ ",
    " }",
    "(implicit)",
    "타락\n",
    "Map Tier: 16\n",
    "지도 등급: ",
    "Item Class: Maps\n",
    "아이템 종류: ",
    "Timeless Jewel",
    "Allocated",
    "1,234",
    "+%",
    "@From ",
    "2026/01/01 12:00:00 123 abc [INFO Client 1] ",
];
const FILE_PIECES: [&str; 16] = [
    "[",
    "]",
    " = ",
    "\"",
    "'''",
    "\n[[x]]\n",
    "{n}",
    "{",
    "}",
    "1e999",
    "-1",
    "99999999999999999999",
    "true",
    "null",
    ",",
    ":",
];
const CHARS: [char; 16] = [
    '\n', '\r', ':', '-', '{', '}', '%', '+', '0', ' ', '\u{feff}', '가', '"', '/', '[', ',',
];

fn pick(rng: &mut u64, len: usize) -> usize {
    (xorshift64(rng) % len as u64) as usize
}

fn mutate(seed: &str, rng: &mut u64, pieces: &[&str]) -> String {
    let mut chars: Vec<char> = seed.chars().collect();
    for _ in 0..1 + xorshift64(rng) % 8 {
        let len = chars.len();
        match xorshift64(rng) % 6 {
            0 if len > 0 => {
                chars.remove(pick(rng, len));
            }
            1 => chars.insert(pick(rng, len + 1), CHARS[pick(rng, CHARS.len())]),
            2 if len > 0 => {
                let start = pick(rng, len);
                let end = start + pick(rng, len - start + 1);
                chars.drain(start..end);
            }
            3 => {
                let at = pick(rng, len + 1);
                let piece = pieces[pick(rng, pieces.len())];
                chars.splice(at..at, piece.chars());
            }
            4 if len > 0 => {
                let start = pick(rng, len);
                let end = start + pick(rng, (len - start).min(64) + 1);
                let copy = chars[start..end].to_vec();
                chars.splice(end..end, copy);
            }
            _ => chars.truncate(pick(rng, len + 1)),
        }
    }
    chars.into_iter().collect()
}

fn read_dir_texts(dir: &Path) -> Vec<String> {
    let mut paths: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.is_file())
        .collect();
    paths.sort();
    paths
        .iter()
        .filter_map(|path| fs::read_to_string(path).ok())
        .collect()
}

#[test]
fn mutated_clipboard_and_log_text_never_panics() {
    let pack = DataPack::load(
        &Path::new(ROOT).join("tests/fixtures/datapack-mini"),
        Game::Poe1,
    )
    .unwrap();
    let items = read_dir_texts(&Path::new(ROOT).join("tests/fixtures/item_text"));
    let logs = read_dir_texts(&Path::new(ROOT).join("tests/fixtures/logs"));
    let map_settings = exile_core::map_info::MapInfoSettings::default();
    let mut rng = 0x1234_5678_9abc_def1;
    for round in 0..4_000 {
        let clip = mutate(&items[round % items.len()], &mut rng, &ITEM_PIECES);
        if let Ok(item) = exile_core::item_text::parse(&clip, &pack) {
            let _ = exile_core::item_menu::build(&item, &clip, &pack);
            let _ = exile_core::map_info::parse_map(&item, &clip, &map_settings);
            let _ = exile_core::essence::notes(&item, &pack);
        }
        let _ = exile_core::anoints::clipboard_stock(&clip, &pack);
        let _ = exile_core::item_menu::parse_legion(&clip);
        let _ = exile_core::pob::notes::parse_notes(&clip);
        let _ = exile_core::pob::link::parse_pobbin(&clip);
        let _ = exile_core::notepad::single_line(&clip);

        let log = mutate(&logs[round % logs.len()], &mut rng, &ITEM_PIECES);
        for line in log.lines() {
            let _ = exile_core::log::parse_line(line);
            let _ = exile_core::log::parse_log_time(line);
        }
    }
}

#[test]
fn mutated_user_files_never_panic() {
    let repo = Path::new(ROOT).join("../..");
    let guides: Vec<String> = {
        let mut paths: Vec<_> = fs::read_dir(repo.join("guide"))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "toml"))
            .collect();
        paths.sort();
        paths
            .iter()
            .map(|path| fs::read_to_string(path).unwrap())
            .collect()
    };
    let searches = [
        exile_core::search_strings::default_toml(Game::Poe1),
        exile_core::search_strings::default_toml(Game::Poe2),
    ];
    let file = Path::new("user.toml");
    let mut rng = 0x9abc_def1_2345_6789;
    for round in 0..600 {
        let text = mutate(searches[round % 2], &mut rng, &FILE_PIECES);
        if let Ok(search) = exile_core::search_strings::SearchStrings::parse(file, &text) {
            let _ = search.to_toml();
            let _ = search.issues(None);
        }
        let text = mutate(&guides[round % guides.len()], &mut rng, &FILE_PIECES);
        let _ = exile_core::guide::parse_file(file, &text);
        let text = mutate("{a} 처치 {b}", &mut rng, &FILE_PIECES);
        let _ = exile_core::guide::placeholder::parse_template(&text);
        let text = mutate(exile_core::DEFAULT_SETTINGS_TOML, &mut rng, &FILE_PIECES);
        let _ = exile_core::Settings::parse(file, &text);
    }
}

#[test]
fn datapack_with_one_mutated_file_never_panics() {
    let source = Path::new(ROOT).join("tests/fixtures/datapack-mini");
    let temp = tempfile::tempdir().unwrap();
    let mut rng = 0x0f1e_2d3c_4b5a_6978;
    for round in 0..120 {
        let dir = temp.path().join(round.to_string());
        for name in MINI_PACK_FILES {
            let target = dir.join(name);
            fs::create_dir_all(target.parent().unwrap()).unwrap();
            fs::copy(source.join(name), target).unwrap();
        }
        fs::create_dir_all(dir.join("guide")).unwrap();
        if round == 0 {
            DataPack::load(&dir, Game::Poe1).expect("변형 전 임시 팩은 로드돼야 합니다");
        }
        let name = MINI_PACK_FILES[round % MINI_PACK_FILES.len()];
        let text = fs::read_to_string(source.join(name)).unwrap();
        fs::write(dir.join(name), mutate(&text, &mut rng, &FILE_PIECES)).unwrap();
        let _ = DataPack::load(&dir, Game::Poe1);
    }
}
