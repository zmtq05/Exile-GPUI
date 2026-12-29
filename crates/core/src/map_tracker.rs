use std::{
    collections::{HashMap, HashSet, VecDeque},
    ops::Range,
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};

use jiff::{Timestamp, civil::DateTime, tz::Offset};
use serde::{Deserialize, Serialize};

use crate::{
    datapack::{Names, is_hideout},
    game::Game,
    ids::{AreaId, NpcId},
    log::LogEvent,
    timer::{CampaignClock, is_campaign_act},
};

pub const MAP_RUNS_CSV_HEADER: &str =
    "시작 시각(한국),지역 ID,지역 이름,지역 레벨,소요 시간(초),사망,포털,콘텐츠,메모\n";
pub const MAX_RECENT_RUNS: usize = 50;
pub const MAX_MAP_NOTES: usize = 8;
const MAP_NOTE_CHARS: usize = 120;
const RUN_NOTE_SEPARATOR: &str = "; ";
/// 기록 하나에 붙는 메모 전체. 메모 8개를 구분자로 이은 길이를 담는다.
pub const RUN_NOTE_CHARS: usize = MAX_MAP_NOTES * (MAP_NOTE_CHARS + RUN_NOTE_SEPARATOR.len());
const MAX_NOTE_RUNS: u32 = 99;
const MAX_FINISHED_SEEDED_INSTANCES: usize = 64;
/// 한국 시각. 서머타임이 없어 PC 시간대와 관계없이 고정한다.
const KOREA: Offset = jiff::tz::offset(9);

fn korea_time(time: SystemTime) -> DateTime {
    KOREA.to_datetime(Timestamp::try_from(time).unwrap_or_default())
}

/// 기록에 남기는 시작 시각. 예: `2026-12-19T22:31:05+09:00`
pub fn run_stamp(time: SystemTime) -> String {
    korea_time(time)
        .strftime("%Y-%m-%dT%H:%M:%S+09:00")
        .to_string()
}

fn started_in_korea(started_at: &str) -> Option<DateTime> {
    let time: Timestamp = started_at.parse().ok()?;
    Some(KOREA.to_datetime(time))
}

/// 목록에 보이는 시작 시각. 예: `12/19 22:31`. 읽을 수 없는 시각은 None.
pub fn run_time_label(started_at: &str) -> Option<String> {
    started_in_korea(started_at).map(|start| start.strftime("%m/%d %H:%M").to_string())
}

/// 한국 날짜로 나눈 최근 기록 묶음.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunDay {
    Today,
    Yesterday,
    Earlier,
}

impl RunDay {
    /// 읽을 수 없는 시각은 `Earlier`로 본다.
    pub fn of(started_at: &str, now: SystemTime) -> Self {
        let today = korea_time(now).date();
        match started_in_korea(started_at).map(|start| start.date()) {
            Some(day) if day == today => Self::Today,
            Some(day) if today.yesterday().is_ok_and(|yesterday| day == yesterday) => {
                Self::Yesterday
            }
            _ => Self::Earlier,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Today => "오늘",
            Self::Yesterday => "어제",
            Self::Earlier => "이전",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeagueMechanic {
    Blight,
    Delirium,
    Expedition,
    Incursion,
    Bestiary,
    Betrayal,
    Delve,
    Ultimatum,
    Maven,
    Harvest,
}

impl LeagueMechanic {
    pub const ALL: [Self; 10] = [
        Self::Blight,
        Self::Delirium,
        Self::Expedition,
        Self::Incursion,
        Self::Bestiary,
        Self::Betrayal,
        Self::Delve,
        Self::Ultimatum,
        Self::Maven,
        Self::Harvest,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Blight => "역병",
            Self::Delirium => "환영",
            Self::Expedition => "탐험",
            Self::Incursion => "기습",
            Self::Bestiary => "야수",
            Self::Betrayal => "배신",
            Self::Delve => "탐광",
            Self::Ultimatum => "결전",
            Self::Maven => "메이븐",
            Self::Harvest => "수확",
        }
    }

    /// 설정 파일에 적는 이름.
    pub fn id(self) -> &'static str {
        match self {
            Self::Blight => "blight",
            Self::Delirium => "delirium",
            Self::Expedition => "expedition",
            Self::Incursion => "incursion",
            Self::Bestiary => "bestiary",
            Self::Betrayal => "betrayal",
            Self::Delve => "delve",
            Self::Ultimatum => "ultimatum",
            Self::Maven => "maven",
            Self::Harvest => "harvest",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|mechanic| mechanic.id() == id)
    }

    pub fn from_label(label: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|mechanic| mechanic.label() == label)
    }

    pub fn is_reminder_eligible(self) -> bool {
        !matches!(self, Self::Maven | Self::Harvest | Self::Delirium)
    }
}

const LEAGUE_NPCS: &[(&str, LeagueMechanic)] = {
    use LeagueMechanic::*;
    &[
        ("Metadata/NPC/League/Bestiary/Einhar", Bestiary),
        ("Metadata/NPC/League/Incursion/TreasureHunter", Incursion),
        ("Metadata/NPC/League/Delve/DelveMiner", Delve),
        ("Metadata/NPC/League/Betrayal/BetrayalNinjaCop", Betrayal),
        ("Metadata/Monsters/LeagueBetrayal/BetrayalAislin", Betrayal),
        ("Metadata/Monsters/LeagueBetrayal/BetrayalBreach", Betrayal),
        ("Metadata/Monsters/LeagueBetrayal/BetrayalCameria", Betrayal),
        (
            "Metadata/Monsters/LeagueBetrayal/BetrayalCatarina1",
            Betrayal,
        ),
        ("Metadata/Monsters/LeagueBetrayal/BetrayalElreon", Betrayal),
        (
            "Metadata/Monsters/LeagueBetrayal/BetrayalGravicius",
            Betrayal,
        ),
        ("Metadata/Monsters/LeagueBetrayal/BetrayalGrenn", Betrayal),
        ("Metadata/Monsters/LeagueBetrayal/BetrayalHaku", Betrayal),
        (
            "Metadata/Monsters/LeagueBetrayal/BetrayalHillock_",
            Betrayal,
        ),
        ("Metadata/Monsters/LeagueBetrayal/BetrayalJanus", Betrayal),
        ("Metadata/Monsters/LeagueBetrayal/BetrayalKeema", Betrayal),
        ("Metadata/Monsters/LeagueBetrayal/BetrayalLeo", Betrayal),
        ("Metadata/Monsters/LeagueBetrayal/BetrayalRiker", Betrayal),
        ("Metadata/Monsters/LeagueBetrayal/BetrayalRin", Betrayal),
        ("Metadata/Monsters/LeagueBetrayal/BetrayalThane", Betrayal),
        ("Metadata/Monsters/LeagueBetrayal/BetrayalTora", Betrayal),
        ("Metadata/Monsters/LeagueBetrayal/BetrayalVagan", Betrayal),
        ("Metadata/Monsters/LeagueBetrayal/BetrayalVorici", Betrayal),
        ("Metadata/NPC/League/Blight/BlightBuilder", Blight),
        ("Metadata/NPC/League/Expedition/Saga", Expedition),
        ("Metadata/NPC/League/Expedition/Gambler", Expedition),
        ("Metadata/NPC/League/Expedition/Haggler", Expedition),
        ("Metadata/NPC/League/Expedition/Dealer", Expedition),
        (
            "Metadata/Monsters/LeagueExpedition/NPC/ExpeditionDannig",
            Expedition,
        ),
        (
            "Metadata/Monsters/LeagueExpedition/NPC/ExpeditionGwennen_",
            Expedition,
        ),
        (
            "Metadata/Monsters/LeagueExpedition/NPC/ExpeditionRog",
            Expedition,
        ),
        (
            "Metadata/Monsters/LeagueExpedition/NPC/ExpeditionTujen",
            Expedition,
        ),
        (
            "Metadata/NPC/League/Harvest/HarvestNPCGardenTutorial",
            Harvest,
        ),
        (
            "Metadata/Monsters/LeagueUltimatum/TrialMaster/TrialMasterBoss",
            Ultimatum,
        ),
        ("Metadata/NPC/League/Ultimatum/UltimatumNPC", Ultimatum),
        ("Metadata/NPC/Epilogue/Maven", Maven),
        ("Metadata/NPC/League/Affliction/StrangeVoice", Delirium),
    ]
};

fn league_mechanic(names: &Names, speaker: &str) -> Option<LeagueMechanic> {
    LEAGUE_NPCS
        .iter()
        .find_map(|&(id, mechanic)| {
            let entry = names.npcs.get(&NpcId::from(id))?;
            [&entry.ko, &entry.en]
                .into_iter()
                .any(|name| !name.is_empty() && name == speaker)
                .then_some(mechanic)
        })
        .or_else(|| {
            matches!(speaker, "Strange Voice" | "The Raven").then_some(LeagueMechanic::Delirium)
        })
}

fn is_league_area(area_id: &str) -> bool {
    let id = area_id.to_ascii_lowercase();
    [
        "affliction",
        "bestiary",
        "betrayal",
        "incursion",
        "heist",
        "sanctum",
        "primordialboss",
        "blight",
        "expedition",
        "harvestleagueboss",
        "maven",
    ]
    .iter()
    .any(|part| id.contains(part))
}

pub fn sanitize_map_note(raw: &str) -> Option<String> {
    sanitize_note_line(raw, MAP_NOTE_CHARS)
}

/// 지난 기록에는 여러 메모를 합친 글까지 담고, 빈 글은 메모 삭제로 처리한다.
pub fn sanitize_run_note(raw: &str) -> String {
    sanitize_note_line(raw, RUN_NOTE_CHARS).unwrap_or_default()
}

fn sanitize_note_line(raw: &str, max_chars: usize) -> Option<String> {
    let line = raw.split(['\r', '\n']).next()?.trim();
    let note: String = line
        .chars()
        .filter(|ch| !ch.is_control())
        .take(max_chars)
        .collect();
    let note = note.trim();
    (!note.is_empty()).then(|| note.to_owned())
}

/// 다음 맵 기록에 붙일 메모. 지울 때까지 남거나, `runs_left`판을 기록한 뒤 사라진다.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapNote {
    pub text: String,
    pub runs_left: Option<u32>,
}

impl MapNote {
    /// `notes`에 더 넣을 수 있는지. 가득 찼거나 같은 글이 있으면 안 된다.
    pub fn fits_in(&self, notes: &[Self]) -> bool {
        notes.len() < MAX_MAP_NOTES && notes.iter().all(|other| other.text != self.text)
    }

    /// 첫 줄만 쓴다. `3#보스`처럼 앞에 붙인 `N#`(1~99)은 남은 판 수로 읽는다.
    pub fn parse(raw: &str) -> Option<Self> {
        let line = raw.split(['\r', '\n']).next()?;
        if let Some((count, text)) = line.split_once('#')
            && let Some(runs) = note_runs(count)
            && let Some(text) = sanitize_map_note(text)
        {
            return Some(Self {
                text,
                runs_left: Some(runs),
            });
        }
        Some(Self {
            text: sanitize_map_note(line)?,
            runs_left: None,
        })
    }
}

fn note_runs(prefix: &str) -> Option<u32> {
    let digits: String = prefix.chars().filter(|ch| !ch.is_control()).collect();
    let digits = digits.trim_start();
    if !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    digits
        .parse()
        .ok()
        .filter(|n| (1..=MAX_NOTE_RUNS).contains(n))
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MapRunKey {
    pub started_at: String,
    pub area_id: String,
}

/// 한 번에 넘기는 완료 기록과 이미 저장한 행의 마지막 메모다.
#[derive(Debug, Default)]
pub struct MapRunChanges {
    pub finished: Vec<MapRunRecord>,
    pub notes: HashMap<MapRunKey, String>,
}

/// 한 번만 순회해 유일한 대상의 메모 칸만 바꾼다. 실패 후 재시도할 수 있는 요청만 남긴다.
pub fn apply_map_run_notes(
    bytes: &[u8],
    notes: &mut HashMap<MapRunKey, String>,
) -> Option<Vec<u8>> {
    let mut seen = HashSet::new();
    let mut positions = Vec::new();
    for (range, run) in map_run_rows(bytes) {
        let key = MapRunKey {
            started_at: run.started_at,
            area_id: run.area_id,
        };
        if !notes.contains_key(&key) {
            continue;
        }
        if let Some(range) = range
            && seen.insert(key.clone())
        {
            positions.push((range, key));
        } else {
            notes.remove(&key);
        }
    }
    notes.retain(|key, _| seen.contains(key));
    if notes.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len());
    let mut cursor = 0;
    for (range, key) in positions {
        if let Some(note) = notes.get(&key) {
            out.extend_from_slice(&bytes[cursor..range.start]);
            // 메모 칸 앞이 쉼표가 아니면 콘텐츠·메모 칸이 없는 이전 7열 행이다.
            if !out.ends_with(b",") {
                out.extend_from_slice(b",\"\",");
            }
            out.push(b'"');
            out.extend_from_slice(escape_csv(note).as_bytes());
            out.push(b'"');
            cursor = range.end;
        }
    }
    out.extend_from_slice(&bytes[cursor..]);
    Some(out)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AreaKind {
    Hideout,
    Town,
    Map,
    Side,
    Other,
}

impl AreaKind {
    /// 맵핑 중인 지역. 맵 사이에 들르는 은신처도 든다.
    pub fn is_mapping(self) -> bool {
        match self {
            Self::Map | Self::Side | Self::Hideout => true,
            Self::Town | Self::Other => false,
        }
    }
}

const POE1_RUN_PREFIXES: [&str; 17] = [
    "maven",
    "betrayal",
    "incursion",
    "heist",
    "legionleague",
    "expedition",
    "atlasexilesboss",
    "breachboss",
    "affliction",
    "bestiary",
    "sanctum",
    "synthesis",
    "azmeri",
    "harvestleagueboss",
    "chayulaleaguetowerboss",
    "faridunleagueboss",
    "auguryleagueboss",
];
const POE2_RUN_PREFIXES: [&str; 4] = [
    "breach",
    "ritual",
    "expeditionlogbook",
    "expeditionleagueboss",
];
const HUB_PREFIXES: [&str; 4] = ["heisthub", "menagerie", "sanctumfoyer", "abyss_hub"];

fn starts_with_any(id: &str, prefixes: &[&str]) -> bool {
    prefixes.iter().any(|prefix| {
        id.get(..prefix.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
    })
}

pub fn classify_area(game: Game, area: &AreaId, names: &Names, inside_run: bool) -> AreaKind {
    let id = area.as_str();
    if game == Game::Poe2 && id.starts_with("MapHideout") && id.ends_with("Claimable") {
        return AreaKind::Map;
    }
    if is_hideout(area) || starts_with_any(id, &HUB_PREFIXES) {
        return AreaKind::Hideout;
    }
    if names.areas.get(area).is_some_and(|entry| entry.is_town)
        || (game == Game::Poe2 && id == "G_Endgame_Town")
    {
        return AreaKind::Town;
    }
    let fallback = if inside_run {
        AreaKind::Side
    } else {
        AreaKind::Other
    };
    if id.starts_with("MapSideArea")
        || id == "MapLeaguePortal"
        || (game == Game::Poe2 && starts_with_any(id, &["abyss_depths", "abyss_boss"]))
    {
        return fallback;
    }
    let content = match game {
        Game::Poe1 => &POE1_RUN_PREFIXES[..],
        Game::Poe2 => &POE2_RUN_PREFIXES[..],
    };
    if id.starts_with("Map") || starts_with_any(id, content) {
        AreaKind::Map
    } else if game == Game::Poe2 && id.starts_with('G') {
        AreaKind::Other
    } else {
        fallback
    }
}

/// 액트 가이드가 필요 없는 지역인지. 맵과 전직 시험 안이면 `Some(true)`, 은신처·마을·캠페인이면
/// `Some(false)`. 맵과 캠페인 양쪽에서 들어가는 지역처럼 알 수 없으면 None이고, 직전 판단을 유지한다.
/// 전직 시험의 입구(지망자의 광장, `G2_13`, `G3_10_Airlock`)는 가이드가 안내하는 캠페인 지역이다.
pub fn hides_act_guide(game: Game, area: &AreaId, names: &Names) -> Option<bool> {
    let id = area.as_str();
    match classify_area(game, area, names, false) {
        AreaKind::Hideout | AreaKind::Town => return Some(false),
        AreaKind::Map => return Some(true),
        AreaKind::Side | AreaKind::Other => {}
    }
    let trial = match game {
        Game::Poe1 => starts_with_any(id, &["endgame_labyrinth"]) || crate::lab::is_lab_room(id),
        Game::Poe2 => id == "G3_10" || starts_with_any(id, &["sanctum_"]),
    };
    if trial || id.starts_with("Map") {
        return Some(true);
    }
    if game == Game::Poe2 && starts_with_any(id, &["abyss_"]) {
        return None;
    }
    names
        .areas
        .get(area)
        .is_some_and(|entry| is_campaign_act(game, entry.act))
        .then_some(false)
}

/// The area level can include modifiers, so the result is an estimate.
pub fn estimated_waystone_tier(level: u32) -> Option<u32> {
    (65..=80).contains(&level).then(|| level - 64)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveMapSnapshot {
    pub generation: u64,
    pub area_id: String,
    pub name: String,
    pub level: u32,
    pub elapsed_secs: u64,
    pub deaths: u32,
    pub portals: u32,
    pub mechanics: Vec<LeagueMechanic>,
    pub active: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapRunRecord {
    pub started_at: String,
    pub area_id: String,
    pub name: String,
    pub level: u32,
    pub elapsed_secs: u64,
    pub deaths: u32,
    pub portals: u32,
    pub mechanics: Vec<LeagueMechanic>,
    pub note: String,
}

/// Every valid row, newest first.
pub fn parse_all_map_runs_csv(text: &str) -> Vec<MapRunRecord> {
    let mut runs: Vec<_> = map_run_rows(text.as_bytes()).map(|(_, run)| run).collect();
    runs.reverse();
    runs
}

/// 통계에는 모든 유효한 기록을 반영하고 최근 목록만 최신순으로 보관한다.
pub fn parse_map_history_csv(text: &str) -> (Vec<MapRunRecord>, MapHistoryStats) {
    let mut recent = VecDeque::new();
    let mut areas = Vec::new();
    // 파일을 읽는 동안만 색인을 두고 표시 순서는 처음 나온 순서로 유지한다.
    let mut indices = HashMap::new();
    for (_, run) in map_run_rows(text.as_bytes()) {
        let index = match indices.get(&run.area_id) {
            Some(&index) => index,
            None => {
                let index = areas.len();
                areas.push(MapAreaStat::new(&run.area_id));
                indices.insert(run.area_id.clone(), index);
                index
            }
        };
        areas[index].add(&run);
        if recent.len() == MAX_RECENT_RUNS {
            recent.pop_back();
        }
        recent.push_front(run);
    }
    (
        recent.into(),
        MapHistoryStats {
            areas: Arc::new(areas),
        },
    )
}

/// 오래된 기록부터 읽는다. 범위는 원문에서 줄바꿈을 제외한 메모 칸이고, 이전 7열 행이면 행 끝의 빈 범위다.
fn map_run_rows(bytes: &[u8]) -> impl Iterator<Item = (Option<Range<usize>>, MapRunRecord)> {
    let body = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let mut offset = bytes.len() - body.len();
    body.split_inclusive(|&b| b == b'\n')
        .filter_map(move |line| {
            let start = offset;
            offset += line.len();
            let line = String::from_utf8_lossy(line);
            let row = line.trim_end_matches(['\r', '\n']);
            let (run, note_len) = parse_map_run_row(row)?;
            // 손상된 행도 중복 판정에 쓰되 원본의 바이트 위치가 달라질 수 있어 고치지 않는다.
            let range = matches!(line, std::borrow::Cow::Borrowed(_)).then(|| {
                let end = start + row.len();
                end - note_len..end
            });
            Some((range, run))
        })
}

fn parse_map_run_row(line: &str) -> Option<(MapRunRecord, usize)> {
    let mut rest = Some(line);
    let mut fields = [const { String::new() }; 7];
    for field in &mut fields {
        let (value, next) = parse_csv_field(rest?)?;
        *field = value;
        rest = next;
    }
    let (mechanics, note, note_len) = match rest {
        Some(rest) => {
            let (mechanics, note_field) = parse_csv_field(rest)?;
            let note_field = note_field?;
            let (note, extra) = parse_csv_field(note_field)?;
            if extra.is_some() {
                return None;
            }
            (mechanics, note, note_field.len())
        }
        None => Default::default(),
    };
    let [
        started_at,
        area_id,
        name,
        level,
        elapsed_secs,
        deaths,
        portals,
    ] = fields;
    let run = MapRunRecord {
        started_at: restore_csv_text(started_at),
        area_id: restore_csv_text(area_id),
        name: restore_csv_text(name),
        level: level.parse().ok()?,
        elapsed_secs: elapsed_secs.parse().ok()?,
        deaths: deaths.parse().ok()?,
        portals: portals.parse().ok()?,
        mechanics: mechanics
            .split(',')
            .filter_map(|label| LeagueMechanic::from_label(label.trim()))
            .collect(),
        note: restore_csv_text(note),
    };
    Some((run, note_len))
}

fn parse_csv_field(input: &str) -> Option<(String, Option<&str>)> {
    if let Some(mut quoted) = input.strip_prefix('"') {
        let mut value = String::new();
        loop {
            let (part, after_quote) = quoted.split_once('"')?;
            value.push_str(part);
            if let Some(rest) = after_quote.strip_prefix('"') {
                value.push('"');
                quoted = rest;
            } else if after_quote.is_empty() {
                return Some((value, None));
            } else {
                return Some((value, Some(after_quote.strip_prefix(',')?)));
            }
        }
    }

    let (value, rest) = match input.split_once(',') {
        Some((value, rest)) => (value, Some(rest)),
        None => (input, None),
    };
    (!value.contains('"')).then(|| (value.to_owned(), rest))
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MapSessionStats {
    pub completed_runs: u32,
    pub total_secs: u64,
    pub avg_secs: u64,
    pub total_deaths: u32,
    pub total_portals: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MechanicStat {
    pub mechanic: LeagueMechanic,
    pub runs: u32,
    pub avg_secs: u64,
}

pub fn mechanic_stats(runs: &[MapRunRecord]) -> Vec<MechanicStat> {
    let mut stats: Vec<MechanicStat> = LeagueMechanic::ALL
        .into_iter()
        .filter_map(|mechanic| {
            let (count, total) = runs
                .iter()
                .filter(|run| run.mechanics.contains(&mechanic))
                .fold((0u32, 0u64), |(count, total), run| {
                    (count + 1, total.saturating_add(run.elapsed_secs))
                });
            (count > 0).then(|| MechanicStat {
                mechanic,
                runs: count,
                avg_secs: total / u64::from(count),
            })
        })
        .collect();
    stats.sort_by_key(|stat| std::cmp::Reverse(stat.runs));
    stats
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MapAreaStat {
    pub area_id: String,
    pub name: String,
    pub runs: u32,
    pub total_secs: u64,
    /// Fastest run longer than zero seconds.
    pub best_secs: Option<u64>,
    pub deaths: u32,
    pub runs_with_deaths: u32,
}

impl MapAreaStat {
    fn new(area_id: &str) -> Self {
        Self {
            area_id: area_id.to_owned(),
            ..Self::default()
        }
    }

    pub fn avg_secs(&self) -> u64 {
        self.total_secs
            .checked_div(u64::from(self.runs))
            .unwrap_or(0)
    }

    /// Share of runs with at least one death, in whole percent.
    pub fn death_rate_percent(&self) -> u32 {
        if self.runs == 0 {
            return 0;
        }
        let rate = (u64::from(self.runs_with_deaths) * 100 + u64::from(self.runs) / 2)
            / u64::from(self.runs);
        u32::try_from(rate).unwrap_or(u32::MAX)
    }

    fn add(&mut self, run: &MapRunRecord) {
        if !run.name.is_empty() {
            self.name.clone_from(&run.name);
        }
        self.runs = self.runs.saturating_add(1);
        self.total_secs = self.total_secs.saturating_add(run.elapsed_secs);
        if run.elapsed_secs > 0 {
            self.best_secs = Some(
                self.best_secs
                    .map_or(run.elapsed_secs, |best| best.min(run.elapsed_secs)),
            );
        }
        self.deaths = self.deaths.saturating_add(run.deaths);
        if run.deaths > 0 {
            self.runs_with_deaths = self.runs_with_deaths.saturating_add(1);
        }
    }

    fn merge_counts(&mut self, newer: &Self) {
        self.runs = self.runs.saturating_add(newer.runs);
        self.total_secs = self.total_secs.saturating_add(newer.total_secs);
        self.best_secs = match (self.best_secs, newer.best_secs) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        self.deaths = self.deaths.saturating_add(newer.deaths);
        self.runs_with_deaths = self.runs_with_deaths.saturating_add(newer.runs_with_deaths);
    }
}

/// Per-map totals over every saved run, kept in first-seen order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MapHistoryStats {
    pub areas: Arc<Vec<MapAreaStat>>,
}

impl MapHistoryStats {
    pub fn from_oldest_first<'a>(runs: impl IntoIterator<Item = &'a MapRunRecord>) -> Self {
        let mut stats = Self::default();
        for run in runs {
            stats.add(run);
        }
        stats
    }

    pub fn is_empty(&self) -> bool {
        self.areas.is_empty()
    }

    pub fn add(&mut self, run: &MapRunRecord) {
        self.entry(&run.area_id).add(run);
    }

    /// Folds in totals recorded after `self`, so newer names win.
    pub fn merge(&mut self, newer: &Self) {
        for area in newer.areas.iter() {
            let previous = self.entry(&area.area_id);
            if !area.name.is_empty() {
                previous.name.clone_from(&area.name);
            }
            previous.merge_counts(area);
        }
    }

    pub fn total(&self) -> MapAreaStat {
        let mut total = MapAreaStat::default();
        for area in self.areas.iter() {
            total.merge_counts(area);
        }
        total
    }

    fn entry(&mut self, area_id: &str) -> &mut MapAreaStat {
        let areas = Arc::make_mut(&mut self.areas);
        let index = match areas.iter().position(|area| area.area_id == area_id) {
            Some(index) => index,
            None => {
                areas.push(MapAreaStat::new(area_id));
                areas.len() - 1
            }
        };
        &mut areas[index]
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MapTrackerSnapshot {
    pub current: Option<ActiveMapSnapshot>,
    pub stats: MapSessionStats,
    pub recent_runs: Vec<MapRunRecord>,
    pub history: MapHistoryStats,
    /// 메모가 바뀌었다가 같은 값으로 돌아와도 이전 삭제 요청을 구분한다.
    pub notes_revision: u64,
    pub notes: Vec<MapNote>,
}

#[derive(PartialEq, Eq)]
enum Location {
    InMap,
    /// PoE2 맵 안에서 사망했다. 부활하면 같은 맵이 새 시드로 생성될 수 있다.
    DiedInMap,
    InSide,
    Outside,
}

/// 시드가 없을 때만 지역 레벨로 재입장을 구분한다.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MapInstanceKey {
    pub(crate) area: String,
    generation: MapGeneration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MapGeneration {
    Seed(u64),
    Unseeded(u32),
}

impl MapInstanceKey {
    pub(crate) fn new(area: &str, seed: Option<u64>, level: u32) -> Self {
        Self {
            area: area.to_owned(),
            generation: seed.map_or(MapGeneration::Unseeded(level), MapGeneration::Seed),
        }
    }

    fn seeded(&self) -> bool {
        matches!(self.generation, MapGeneration::Seed(_))
    }
}

struct ActiveMap {
    run_generation: u64,
    started_at: String,
    instance: MapInstanceKey,
    name: String,
    level: u32,
    elapsed: Duration,
    deaths: u32,
    portals: u32,
    mechanics: Vec<LeagueMechanic>,
    location: Location,
    reminded_count: usize,
}

#[derive(PartialEq, Eq)]
enum HistoryState {
    Awaiting,
    ResetBeforeLoad,
    Applied,
}

pub struct MapTracker {
    game: Game,
    track_side_areas: bool,
    untracked_mechanics: Vec<LeagueMechanic>,
    active: Option<ActiveMap>,
    finished_seeded_instances: VecDeque<MapInstanceKey>,
    awaiting_name_generation: Option<u64>,
    run_generation: u64,
    clock: CampaignClock,
    stats: MapSessionStats,
    recent_runs: Vec<MapRunRecord>,
    history: MapHistoryStats,
    history_state: HistoryState,
    changes: MapRunChanges,
    notes_revision: u64,
    notes: Vec<MapNote>,
}

impl Default for MapTracker {
    fn default() -> Self {
        Self {
            game: Game::default(),
            track_side_areas: true,
            untracked_mechanics: Vec::new(),
            active: None,
            finished_seeded_instances: VecDeque::new(),
            awaiting_name_generation: None,
            run_generation: 0,
            clock: CampaignClock::default(),
            stats: MapSessionStats::default(),
            recent_runs: Vec::new(),
            history: MapHistoryStats::default(),
            history_state: HistoryState::Awaiting,
            changes: MapRunChanges::default(),
            notes_revision: 0,
            notes: Vec::new(),
        }
    }
}

impl MapTracker {
    pub fn set_track_side_areas(&mut self, enabled: bool) {
        if self.track_side_areas == enabled {
            return;
        }
        self.track_side_areas = enabled;
        if self
            .active
            .as_ref()
            .is_some_and(|active| active.location == Location::InSide)
        {
            if !enabled {
                self.clock.stop();
            } else if !self.clock.running() {
                self.clock.start();
            }
        }
    }

    /// 감지하지 않을 콘텐츠. 이미 기록한 콘텐츠는 지우지 않는다.
    pub fn set_untracked_mechanics(&mut self, untracked: Vec<LeagueMechanic>) {
        self.untracked_mechanics = untracked;
    }

    /// 게임 포털 키를 눌렀을 때 알릴 콘텐츠. 맵(또는 그 곁가지 지역) 안에서만 돌려주고,
    /// 마지막 알림 이후 알림 대상 콘텐츠를 새로 감지했을 때만 다시 알린다.
    pub fn portal_key_pressed(&mut self) -> Option<Vec<LeagueMechanic>> {
        let active = self
            .active
            .as_mut()
            .filter(|active| active.location != Location::Outside)?;
        let should_remind = |mechanic: &LeagueMechanic| {
            mechanic.is_reminder_eligible() && !self.untracked_mechanics.contains(mechanic)
        };
        if !active.mechanics[active.reminded_count..]
            .iter()
            .any(should_remind)
        {
            return None;
        }
        active.reminded_count = active.mechanics.len();
        let mechanics = active
            .mechanics
            .iter()
            .copied()
            .filter(should_remind)
            .collect();
        Some(mechanics)
    }

    /// 지금 재고 있는 맵의 번호.
    pub fn active_run(&self) -> Option<u64> {
        self.active.as_ref().map(|active| active.run_generation)
    }

    /// 같은 글의 메모가 있으면 남은 판 수만 바꾼다. 가득 차면 거부한다.
    pub fn add_note(&mut self, note: MapNote) -> bool {
        if let Some(existing) = self.notes.iter_mut().find(|n| n.text == note.text) {
            if *existing == note {
                return false;
            }
            *existing = note;
        } else {
            if self.notes.len() >= MAX_MAP_NOTES {
                return false;
            }
            self.notes.push(note);
        }
        self.notes_revision += 1;
        true
    }

    pub fn notes(&self) -> &[MapNote] {
        &self.notes
    }

    /// 저장한 메모를 되돌린다. 손으로 고친 파일도 입력란과 같은 한도를 지킨다.
    pub fn restore_notes(&mut self, notes: &[MapNote]) {
        for note in notes {
            if let Some(text) = sanitize_map_note(&note.text)
                && note
                    .runs_left
                    .is_none_or(|runs| (1..=MAX_NOTE_RUNS).contains(&runs))
            {
                self.add_note(MapNote {
                    text,
                    runs_left: note.runs_left,
                });
            }
        }
    }

    /// 방금 지운 메모를 있던 자리에 되돌린다.
    pub fn insert_note(&mut self, index: usize, note: MapNote) -> bool {
        let accepted = note.fits_in(&self.notes);
        if accepted {
            self.notes.insert(index.min(self.notes.len()), note);
            self.notes_revision += 1;
        }
        accepted
    }

    pub fn remove_note(&mut self, text: &str) -> bool {
        let before = self.notes.len();
        self.notes.retain(|note| note.text != text);
        let changed = self.notes.len() != before;
        if changed {
            self.notes_revision += 1;
        }
        changed
    }

    pub fn clear_notes_if_unchanged(&mut self, revision: u64, expected: &[MapNote]) -> bool {
        if self.notes_revision != revision || expected.is_empty() || self.notes != expected {
            return false;
        }
        self.notes.clear();
        self.notes_revision += 1;
        true
    }

    /// 최근 기록의 메모를 바꾼다. 빈 글은 메모를 지운다.
    /// 시작 시각과 지역 ID가 같은 기록이 여럿이면 어느 행인지 알 수 없어 바꾸지 않는다.
    pub fn edit_run_note(&mut self, started_at: &str, area_id: &str, raw: &str) -> bool {
        let note = sanitize_run_note(raw);
        let mut matches = self
            .recent_runs
            .iter_mut()
            .filter(|run| run.started_at == started_at && run.area_id == area_id);
        let (Some(run), None) = (matches.next(), matches.next()) else {
            return false;
        };
        if run.note == note {
            return false;
        }
        run.note.clone_from(&note);
        if let Some(pending) = self
            .changes
            .finished
            .iter_mut()
            .rev()
            .find(|run| run.started_at == started_at && run.area_id == area_id)
        {
            pending.note = note;
        } else {
            self.changes.notes.insert(
                MapRunKey {
                    started_at: started_at.to_owned(),
                    area_id: area_id.to_owned(),
                },
                note,
            );
        }
        true
    }

    pub fn new() -> Self {
        Self::default()
    }

    pub fn for_game(game: Game) -> Self {
        Self {
            game,
            ..Self::default()
        }
    }

    /// 진행 중인 판을 기록하지 않고 버린다. 끝난 판, 세션 통계, 저장한 기록, 메모는 그대로 둔다.
    pub fn discard_active(&mut self) -> bool {
        self.clock.stop();
        self.clock = CampaignClock::default();
        self.awaiting_name_generation = None;
        self.active.take().is_some()
    }

    /// 저장한 맵 기록의 통계를 이미 받았는지.
    pub fn history_seeded(&self) -> bool {
        self.history_state == HistoryState::Applied
    }

    /// 저장한 맵 기록을 아직 받지 않았고 이 트래커가 끝낸 판도 없어, 기록을 읽어 합쳐도 두 번 세지 않는지.
    pub fn can_seed_history(&self) -> bool {
        !self.history_seeded() && self.history.is_empty()
    }

    /// 진행 중이거나 끝난 판이 하나도 없다.
    pub fn is_empty(&self) -> bool {
        self.active.is_none() && self.history.is_empty()
    }

    pub fn has_active(&self) -> bool {
        self.active.is_some()
    }

    pub fn is_ticking(&self) -> bool {
        self.active
            .as_ref()
            .is_some_and(|active| active.location != Location::Outside)
    }

    pub fn on_log(
        &mut self,
        event: &LogEvent,
        names: &Names,
        now: Instant,
        foreground: bool,
        input_age: Option<Duration>,
        stamp: impl FnOnce() -> String,
    ) -> bool {
        match event {
            LogEvent::AreaGenerated { level, area, seed } => {
                let was_ticking = self.is_ticking();
                let mut changed = self.sample(now, foreground, input_age);
                let kind = classify_area(self.game, area, names, was_ticking);
                match kind {
                    AreaKind::Map => {
                        let instance = MapInstanceKey::new(area.as_str(), *seed, *level);
                        if self.finished_seeded_instances.contains(&instance) {
                            self.awaiting_name_generation = None;
                            if let Some(active) = &mut self.active {
                                active.location = Location::Outside;
                            }
                            self.clock.stop();
                            return changed || was_ticking;
                        }
                        if let Some(active) = self.active.as_mut().filter(|active| {
                            // 부활과 성역 방 이동은 인스턴스가 바뀌어도 한 판으로 기록한다.
                            active.instance == instance
                                || (active.instance.area == instance.area
                                    && active.level == *level
                                    && active.instance.seeded()
                                    && instance.seeded()
                                    && match self.game {
                                        // 성역은 같은 층에서도 방마다 시드가 바뀐다.
                                        Game::Poe1 => {
                                            active.location == Location::InMap
                                                && starts_with_any(area.as_str(), &["sanctum"])
                                        }
                                        Game::Poe2 => active.location == Location::DiedInMap,
                                    })
                        }) {
                            if active.location == Location::Outside {
                                active.portals = active.portals.saturating_add(1);
                                changed = true;
                            }
                            active.instance = instance;
                            active.location = Location::InMap;
                            self.awaiting_name_generation = None;
                        } else {
                            self.finalize_active();
                            self.run_generation += 1;
                            // A name-only notice may still belong to the previous run.
                            self.awaiting_name_generation
                                .get_or_insert(self.run_generation);
                            self.active = Some(ActiveMap {
                                run_generation: self.run_generation,
                                started_at: stamp(),
                                instance,
                                name: names.areas.get(area).map_or_else(
                                    || area.as_str().to_owned(),
                                    |entry| entry.ko.clone(),
                                ),
                                level: *level,
                                elapsed: Duration::ZERO,
                                deaths: 0,
                                portals: 1,
                                mechanics: Vec::new(),
                                location: Location::InMap,
                                reminded_count: 0,
                            });
                            changed = true;
                        }
                        if !self.clock.running() {
                            self.clock.start();
                            self.sample(now, foreground, input_age);
                        }
                        changed
                    }
                    AreaKind::Side => {
                        self.awaiting_name_generation = None;
                        if !self.track_side_areas {
                            self.clock.stop();
                        } else if self.active.is_some() && !self.clock.running() {
                            self.clock.start();
                            self.sample(now, foreground, input_age);
                        }
                        if let Some(active) = self.active.as_mut() {
                            active.location = Location::InSide;
                        }
                        changed
                    }
                    AreaKind::Hideout | AreaKind::Town | AreaKind::Other => {
                        self.awaiting_name_generation = None;
                        if let Some(active) = &mut self.active {
                            active.location = Location::Outside;
                        }
                        self.clock.stop();
                        changed || was_ticking
                    }
                }
            }
            LogEvent::LoginServerConnected => self.on_log_paused(now, foreground, input_age),
            LogEvent::AreaEntered { name } => {
                let name = name.trim();
                let generation = self.awaiting_name_generation.take();
                let Some(active) = self
                    .active
                    .as_mut()
                    .filter(|active| generation == Some(active.run_generation))
                else {
                    return false;
                };
                if name.is_empty() || active.name == name {
                    return false;
                }
                active.name = name.to_owned();
                true
            }
            LogEvent::PlayerDeath { .. } => {
                let Some(active) = self
                    .active
                    .as_mut()
                    .filter(|active| active.location != Location::Outside)
                else {
                    return false;
                };
                if self.game == Game::Poe2 && active.location == Location::InMap {
                    active.location = Location::DiedInMap;
                }
                let previous = active.deaths;
                active.deaths = previous.saturating_add(1);
                active.deaths != previous
            }
            LogEvent::NpcDialogue { speaker } => {
                let Some(active) = self.active.as_mut().filter(|active| {
                    matches!(active.location, Location::InMap | Location::DiedInMap)
                        && !is_league_area(&active.instance.area)
                }) else {
                    return false;
                };
                let Some(mechanic) = league_mechanic(names, speaker) else {
                    return false;
                };
                if active.mechanics.contains(&mechanic)
                    || self.untracked_mechanics.contains(&mechanic)
                {
                    return false;
                }
                active.mechanics.push(mechanic);
                true
            }
            LogEvent::PermanentReward { .. }
            | LogEvent::LevelUp { .. }
            | LogEvent::WebRoot { .. }
            | LogEvent::HideoutSpawned
            | LogEvent::InfamousMercenary
            | LogEvent::GraftbloodWarning => false,
        }
    }

    pub fn on_log_paused(
        &mut self,
        now: Instant,
        foreground: bool,
        input_age: Option<Duration>,
    ) -> bool {
        let was_ticking = self.is_ticking();
        if was_ticking {
            self.sample(now, foreground, input_age);
            self.clock.stop();
        }
        if let Some(active) = &mut self.active {
            active.location = Location::Outside;
        }
        self.awaiting_name_generation = None;
        was_ticking
    }

    pub fn sample(&mut self, now: Instant, foreground: bool, input_age: Option<Duration>) -> bool {
        let Some(active) = self
            .active
            .as_mut()
            .filter(|active| active.location != Location::Outside)
        else {
            return false;
        };
        let previous = active.elapsed.as_secs();
        let elapsed = self.clock.sample(now, foreground, input_age);
        active.elapsed = active.elapsed.saturating_add(elapsed);
        active.elapsed.as_secs() != previous
    }

    pub fn finish_active(
        &mut self,
        now: Instant,
        foreground: bool,
        input_age: Option<Duration>,
    ) -> bool {
        self.awaiting_name_generation = None;
        self.sample(now, foreground, input_age);
        self.finalize_active()
    }

    pub fn finish_active_generation(
        &mut self,
        generation: u64,
        now: Instant,
        foreground: bool,
        input_age: Option<Duration>,
    ) -> bool {
        let Some(active) = self
            .active
            .as_ref()
            .filter(|active| active.run_generation == generation)
        else {
            return false;
        };
        if active.instance.seeded() {
            if self.finished_seeded_instances.len() == MAX_FINISHED_SEEDED_INSTANCES {
                self.finished_seeded_instances.pop_front();
            }
            self.finished_seeded_instances
                .push_back(active.instance.clone());
        }
        self.sample(now, foreground, input_age);
        self.finalize_active()
    }

    fn finalize_active(&mut self) -> bool {
        let Some(active) = self.active.take() else {
            return false;
        };
        self.clock.stop();
        let run = MapRunRecord {
            started_at: active.started_at,
            area_id: active.instance.area,
            name: active.name,
            level: active.level,
            elapsed_secs: active.elapsed.as_secs(),
            deaths: active.deaths,
            portals: active.portals,
            mechanics: active.mechanics,
            note: self
                .notes
                .iter()
                .map(|note| note.text.as_str())
                .collect::<Vec<_>>()
                .join(RUN_NOTE_SEPARATOR),
        };
        let mut notes_changed = false;
        self.notes.retain_mut(|note| match &mut note.runs_left {
            Some(runs) => {
                notes_changed = true;
                *runs -= 1;
                *runs > 0
            }
            None => true,
        });
        if notes_changed {
            self.notes_revision += 1;
        }
        let stats = &mut self.stats;
        stats.completed_runs = stats.completed_runs.saturating_add(1);
        stats.total_secs = stats.total_secs.saturating_add(run.elapsed_secs);
        stats.avg_secs = stats.total_secs / u64::from(stats.completed_runs);
        stats.total_deaths = stats.total_deaths.saturating_add(run.deaths);
        stats.total_portals = stats.total_portals.saturating_add(run.portals);
        self.changes.finished.push(run.clone());
        self.history.add(&run);
        self.recent_runs.insert(0, run);
        self.recent_runs.truncate(MAX_RECENT_RUNS);
        true
    }

    pub fn reset_session(&mut self, now: Instant, foreground: bool, input_age: Option<Duration>) {
        if !self.is_ticking()
            && let Some(active) = &self.active
        {
            self.finish_active_generation(active.run_generation, now, foreground, input_age);
        }
        self.recent_runs.clear();
        self.stats = MapSessionStats::default();
        if !self.history_seeded() {
            self.history_state = HistoryState::ResetBeforeLoad;
        }
    }

    /// 읽는 동안 끝낸 판은 아직 파일에 쓰지 않아 저장 기록보다 앞에 둔다.
    pub fn seed_history(&mut self, runs: Vec<MapRunRecord>, mut saved: MapHistoryStats) -> bool {
        if self.history_seeded() {
            return false;
        }
        let before = self.recent_runs.len();
        if self.history_state == HistoryState::Awaiting {
            self.recent_runs.extend(runs);
            self.recent_runs.truncate(MAX_RECENT_RUNS);
        }
        self.history_state = HistoryState::Applied;
        if saved.is_empty() {
            return self.recent_runs.len() != before;
        }
        saved.merge(&self.history);
        self.history = saved;
        true
    }

    pub fn take_run_changes(&mut self) -> MapRunChanges {
        std::mem::take(&mut self.changes)
    }

    pub fn session_stats(&self) -> &MapSessionStats {
        &self.stats
    }

    pub fn snapshot(&self) -> MapTrackerSnapshot {
        MapTrackerSnapshot {
            current: self.active.as_ref().map(|active| ActiveMapSnapshot {
                generation: active.run_generation,
                area_id: active.instance.area.clone(),
                name: active.name.clone(),
                level: active.level,
                elapsed_secs: active.elapsed.as_secs(),
                deaths: active.deaths,
                portals: active.portals,
                mechanics: active.mechanics.clone(),
                active: active.location != Location::Outside,
            }),
            stats: self.stats.clone(),
            recent_runs: self.recent_runs.clone(),
            history: self.history.clone(),
            notes_revision: self.notes_revision,
            notes: self.notes.clone(),
        }
    }
}

pub fn map_run_row(run: &MapRunRecord) -> String {
    format!(
        "\"{}\",\"{}\",\"{}\",{},{},{},{},\"{}\",\"{}\"\n",
        escape_csv(&run.started_at),
        escape_csv(&run.area_id),
        escape_csv(&run.name),
        run.level,
        run.elapsed_secs,
        run.deaths,
        run.portals,
        escape_csv(
            &run.mechanics
                .iter()
                .map(|mechanic| mechanic.label())
                .collect::<Vec<_>>()
                .join(", ")
        ),
        escape_csv(&run.note),
    )
}

fn escape_csv(text: &str) -> String {
    let mut sanitized = text.replace(['\r', '\n'], " ");
    if needs_formula_escape(&sanitized) {
        sanitized.insert(0, '\'');
    }
    sanitized.replace('"', "\"\"")
}

fn restore_csv_text(mut text: String) -> String {
    if text.strip_prefix('\'').is_some_and(needs_formula_escape) {
        text.remove(0);
    }
    text
}

fn needs_formula_escape(text: &str) -> bool {
    starts_with_csv_formula(text.trim_start_matches('\''))
}

fn starts_with_csv_formula(text: &str) -> bool {
    text.trim_start_matches(|c: char| c.is_whitespace() || c.is_control())
        .starts_with(['=', '+', '-', '@'])
}
