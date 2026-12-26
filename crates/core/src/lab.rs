use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Deserializer};

pub const LAYOUT_WIDTH: f32 = 1175.0;
pub const LAYOUT_HEIGHT: f32 = 556.0;
pub const CROP: (u32, u32, u32, u32) = (257, 42, 1175, 556);

pub fn layout_size(client_width: u32) -> (u32, u32) {
    let width = (f64::from(client_width) * 53.0 / 128.0).round() as u32;
    let height = (f64::from(width) * f64::from(LAYOUT_HEIGHT) / f64::from(LAYOUT_WIDTH)).round();
    (width.max(1), (height as u32).max(1))
}

pub fn layout_crop(width: u32, height: u32) -> Option<(u32, u32, u32, u32)> {
    let (x, y, w, h) = CROP;
    (width >= x + w && height >= y + h).then_some(CROP)
}

const TRIAL_KO: &str = "지망자의 시험";

#[derive(Debug, Clone, PartialEq)]
pub struct Compass {
    pub date: Option<String>,
    pub difficulty: String,
    pub rooms: Vec<Room>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Room {
    pub id: String,
    pub name: String,
    pub x: f32,
    pub y: f32,
    pub exits: Vec<usize>,
}

#[derive(Debug, thiserror::Error)]
pub enum LabError {
    #[error("미궁 방 데이터가 올바른 JSON이 아닙니다: {0}")]
    Json(#[from] serde_json::Error),
    #[error("미궁 방 데이터에 방이 없습니다")]
    NoRooms,
    #[error("미궁 방 데이터에 난이도가 없습니다")]
    NoDifficulty,
    #[error("미궁 방 ID가 중복되었습니다: {0}")]
    DuplicateRoom(String),
}

#[derive(Deserialize)]
struct RawCompass {
    date: Option<String>,
    #[serde(default)]
    difficulty: String,
    #[serde(default)]
    rooms: Vec<RawRoom>,
}

#[derive(Deserialize)]
struct RawRoom {
    #[serde(deserialize_with = "deserialize_id")]
    id: String,
    name: String,
    #[serde(deserialize_with = "deserialize_coordinate")]
    x: f32,
    #[serde(deserialize_with = "deserialize_coordinate")]
    y: f32,
    #[serde(default)]
    exits: BTreeMap<String, StringOrNumber>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum StringOrNumber {
    Text(String),
    Number(serde_json::Number),
}

fn deserialize_id<'de, D: Deserializer<'de>>(de: D) -> Result<String, D::Error> {
    Ok(match StringOrNumber::deserialize(de)? {
        StringOrNumber::Text(id) => id,
        StringOrNumber::Number(id) => id.to_string(),
    })
}

fn deserialize_coordinate<'de, D: Deserializer<'de>>(de: D) -> Result<f32, D::Error> {
    let coordinate = match StringOrNumber::deserialize(de)? {
        StringOrNumber::Text(text) => text.parse::<f32>().ok(),
        StringOrNumber::Number(number) => number.as_f64().map(|value| value as f32),
    };
    coordinate
        .filter(|value| value.is_finite())
        .ok_or_else(|| serde::de::Error::custom("미궁 방 좌표는 유한한 수여야 합니다"))
}

impl Compass {
    pub fn parse(json: &str) -> Result<Self, LabError> {
        let raw: RawCompass = serde_json::from_str(json)?;
        if raw.rooms.is_empty() {
            return Err(LabError::NoRooms);
        }
        if raw.difficulty.trim().is_empty() {
            return Err(LabError::NoDifficulty);
        }
        let mut ids = HashMap::with_capacity(raw.rooms.len());
        for (index, room) in raw.rooms.iter().enumerate() {
            if ids.insert(room.id.as_str(), index).is_some() {
                return Err(LabError::DuplicateRoom(room.id.clone()));
            }
        }
        let links: Vec<Vec<usize>> = raw
            .rooms
            .iter()
            .map(|room| {
                room.exits
                    .values()
                    .filter_map(|id| match id {
                        StringOrNumber::Text(id) => ids.get(id.as_str()).copied(),
                        StringOrNumber::Number(id) => ids.get(id.to_string().as_str()).copied(),
                    })
                    .collect()
            })
            .collect();
        let rooms = raw
            .rooms
            .into_iter()
            .zip(links)
            .map(|(room, exits)| Room {
                id: room.id,
                name: translate_room_name(&room.name).map_or(room.name, str::to_owned),
                x: room.x,
                y: room.y,
                exits,
            })
            .collect();
        Ok(Self {
            date: raw.date,
            difficulty: raw.difficulty,
            rooms,
        })
    }

    /// `today_utc`는 `YYYYMMDD` 형식이다.
    pub fn is_current(&self, today_utc: &str) -> bool {
        self.date.as_deref().is_none_or(|date| {
            date.is_empty() || date.bytes().filter(|&b| b != b'-').eq(today_utc.bytes())
        })
    }
}

pub fn looks_like_compass_json(text: &str) -> bool {
    text.split("\"difficulty\"").skip(1).any(|tail| {
        tail.trim_start_matches([' ', '\t', '\r', '\n'])
            .starts_with(':')
    })
}

pub fn is_compass_url(text: &str) -> bool {
    let text = text.trim();
    if text.chars().any(char::is_whitespace) {
        return false;
    }
    text.strip_prefix("https://")
        .and_then(|url| url.split_once('/'))
        .is_some_and(|(host, path)| {
            host.eq_ignore_ascii_case("www.poelab.com") && contains_ascii_case(path, ".json")
        })
}

pub fn translate_room_name(english: &str) -> Option<&'static str> {
    const NAMES: [(&str, &str); 25] = [
        ("aspirant's trial", TRIAL_KO),
        ("basilica annex", "교회당 별관"),
        ("basilica atrium", "교회당 안마당"),
        ("basilica halls", "교회당 복도"),
        ("basilica passage", "교회당 통로"),
        ("domain crossing", "영토 교차로"),
        ("domain enclosure", "영토 울타리"),
        ("domain path", "영토 보도"),
        ("domain walkways", "영토 통로"),
        ("estate crossing", "사유지 교차로"),
        ("estate enclosure", "사유지 울타리"),
        ("estate path", "사유지 보도"),
        ("estate walkways", "사유지 통로"),
        ("mansion annex", "대저택 별관"),
        ("mansion atrium", "대저택 안마당"),
        ("mansion halls", "대저택 복도"),
        ("mansion passage", "대저택 통로"),
        ("sanitorium annex", "요양원 별관"),
        ("sanitorium atrium", "요양원 안마당"),
        ("sanitorium halls", "요양원 복도"),
        ("sanitorium passage", "요양원 통로"),
        ("sepulchre annex", "매장소 별관"),
        ("sepulchre atrium", "매장소 안마당"),
        ("sepulchre halls", "매장소 복도"),
        ("sepulchre passage", "매장소 통로"),
    ];
    NAMES
        .iter()
        .find_map(|&(from, to)| english.eq_ignore_ascii_case(from).then_some(to))
}

pub fn abbreviation(name: &str) -> String {
    let after_space = name.split_once(' ').map_or(name, |(_, after)| after);
    name.chars()
        .take(2)
        .chain(std::iter::once(' '))
        .chain(after_space.chars().take(2))
        .collect()
}

pub fn is_plaza(area_id: &str) -> bool {
    contains_ascii_case(area_id, "labyrinth_airlock")
}

pub fn is_lab_area(area_id: &str) -> bool {
    contains_ascii_case(area_id, "labyrinth") && !contains_ascii_case(area_id, "_trials")
}

pub fn is_lab_room(area_id: &str) -> bool {
    is_lab_area(area_id) && !contains_ascii_case(area_id, "airlock")
}

fn contains_ascii_case(text: &str, needle: &str) -> bool {
    text.as_bytes()
        .windows(needle.len())
        .any(|chars| chars.eq_ignore_ascii_case(needle.as_bytes()))
}

/// 마커의 좌상단 `(x, y)`와 한 변의 길이. `scale`은 표시 폭 / `LAYOUT_WIDTH`다.
pub fn marker_rect(room: &Room, scale: f32) -> (f32, f32, f32) {
    (
        (room.x + 12.0) * scale,
        (room.y + 48.0) * scale,
        50.0 * scale,
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Visit {
    Unvisited,
    Live(Option<u64>),
    PriorSection { had_seed: bool },
}

impl Visit {
    fn has_seed(self) -> bool {
        matches!(
            self,
            Self::Live(Some(_)) | Self::PriorSection { had_seed: true }
        )
    }
}

#[derive(Debug)]
pub struct Tracker {
    visits: Vec<Visit>,
    current: Option<usize>,
    last_entered_name: Option<String>,
    seed: Option<u64>,
    awaiting_name: bool,
    in_room: bool,
}

impl Tracker {
    /// 생성 후에는 같은 Compass를 넘긴다. 교체할 때는 `start`로 다시 배치한다.
    pub fn new(room_count: usize) -> Self {
        Self {
            visits: vec![Visit::Unvisited; room_count],
            current: None,
            last_entered_name: None,
            seed: None,
            awaiting_name: false,
            in_room: false,
        }
    }

    pub fn start(
        compass: &Compass,
        current_area_id: &str,
        current_name: Option<&str>,
        initial_seed: Option<u64>,
    ) -> Self {
        let mut tracker = Self::new(compass.rooms.len());
        tracker.on_area(compass, current_area_id, initial_seed);
        if let Some(name) = current_name {
            tracker.on_entered(compass, name);
        }
        tracker
    }

    pub fn on_area(&mut self, compass: &Compass, area_id: &str, seed: Option<u64>) {
        self.in_room = is_lab_room(area_id);
        self.awaiting_name = self.in_room;
        self.seed = if self.in_room { seed } else { None };
        if is_plaza(area_id) {
            self.visits.fill(Visit::Unvisited);
            self.current = None;
            self.last_entered_name = None;
            if !compass.rooms.is_empty() {
                self.select(compass, 0);
            }
        }
    }

    pub fn on_entered(&mut self, compass: &Compass, name: &str) {
        if !std::mem::take(&mut self.awaiting_name) {
            return;
        }
        let current = self.current.filter(|_| self.last_entered_name.is_some());
        name.clone_into(self.last_entered_name.get_or_insert_with(String::new));
        let same_name = |idx: usize| compass.rooms[idx].name.eq_ignore_ascii_case(name);
        let backtrack = self.seed.and_then(|seed| {
            self.visits
                .iter()
                .enumerate()
                .position(|(idx, &visit)| visit == Visit::Live(Some(seed)) && same_name(idx))
        });
        let next = backtrack.or_else(|| match current {
            Some(current) => compass.rooms[current]
                .exits
                .iter()
                .copied()
                .find(|&idx| !self.visits[idx].has_seed() && same_name(idx)),
            None => {
                let trial = self
                    .visits
                    .iter()
                    .zip(&compass.rooms)
                    .position(|(visit, room)| {
                        matches!(visit, Visit::Live(_)) && is_trial(&room.name)
                    });
                let Some(trial) = trial else {
                    return (0..compass.rooms.len())
                        .find(|&idx| !self.visits[idx].has_seed() && same_name(idx));
                };
                // 방 배열 순서는 경로가 아니다. 다음 시험까지 출구로 닿는 후보가 하나일 때만 복구한다.
                let mut seen = vec![false; compass.rooms.len()];
                seen[trial] = true;
                let mut pending = compass.rooms[trial].exits.clone();
                let mut found = None;
                while let Some(idx) = pending.pop() {
                    if std::mem::replace(&mut seen[idx], true)
                        || matches!(self.visits[idx], Visit::PriorSection { .. })
                    {
                        continue;
                    }
                    if !self.visits[idx].has_seed()
                        && same_name(idx)
                        && found.replace(idx).is_some()
                    {
                        return None;
                    }
                    if !is_trial(&compass.rooms[idx].name) {
                        pending.extend(&compass.rooms[idx].exits);
                    }
                }
                found
            }
        });
        if let Some(idx) = next {
            self.select(compass, idx);
        } else {
            self.current = None;
        }
    }

    pub fn current(&self) -> Option<usize> {
        self.current
    }

    pub fn visited(&self, idx: usize) -> bool {
        self.visits
            .get(idx)
            .is_some_and(|&visit| visit != Visit::Unvisited)
    }

    pub fn place(&mut self, compass: &Compass, idx: usize, current_name: &str) -> bool {
        if !compass
            .rooms
            .get(idx)
            .is_some_and(|room| room.name.eq_ignore_ascii_case(current_name))
        {
            return false;
        }
        if let Some(old) = self.current {
            self.visits[old] = Visit::Unvisited;
        }
        current_name.clone_into(self.last_entered_name.get_or_insert_with(String::new));
        self.select(compass, idx);
        true
    }

    pub fn last_entered_name(&self) -> Option<&str> {
        self.last_entered_name.as_deref()
    }

    pub fn neighbor_labels(&self, compass: &Compass) -> Vec<(usize, String)> {
        let Some(current) = self.current.filter(|_| self.in_room) else {
            return Vec::new();
        };
        let room = &compass.rooms[current];
        if room.exits.len() < 2 {
            return Vec::new();
        }
        let cutoff = if is_trial(&room.name) {
            current
        } else {
            usize::MAX
        };
        compass
            .rooms
            .iter()
            .enumerate()
            .filter(|(idx, _)| *idx <= cutoff && room.exits.contains(idx))
            .map(|(idx, room)| (idx, abbreviation(&room.name)))
            .collect()
    }

    fn select(&mut self, compass: &Compass, idx: usize) {
        if is_trial(&compass.rooms[idx].name) {
            for (i, visit) in self.visits.iter_mut().enumerate() {
                // 시험에 들어온 방은 배열에서 시험 뒤에 있어도 이전 구간이다.
                if i < idx || Some(i) == self.current {
                    if *visit != Visit::Unvisited {
                        *visit = Visit::PriorSection {
                            had_seed: visit.has_seed(),
                        };
                    }
                } else {
                    *visit = Visit::Unvisited;
                }
            }
        }
        self.current = Some(idx);
        self.visits[idx] = Visit::Live(self.seed);
    }
}

fn is_trial(name: &str) -> bool {
    name == TRIAL_KO || name.eq_ignore_ascii_case("aspirant's trial")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Availability {
    Missing,
    ImageOnly,
    Tracking,
}

pub fn availability(has_image: bool, compass: Option<&Compass>, today_utc: &str) -> Availability {
    if !has_image || compass.is_some_and(|compass| !compass.is_current(today_utc)) {
        Availability::Missing
    } else if compass.is_some_and(|compass| !compass.difficulty.is_empty()) {
        Availability::Tracking
    } else {
        Availability::ImageOnly
    }
}
