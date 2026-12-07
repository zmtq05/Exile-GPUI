//! Track map runs across side areas and portal re-entry using the foreground and idle clock.

use std::time::{Duration, Instant};

use crate::{
    datapack::{Names, is_hideout},
    game::Game,
    ids::AreaId,
    log::LogEvent,
    timer::{CampaignClock, CampaignCsv},
};

pub const MAP_RUNS_CSV_HEADER: &str =
    "시작 시각(UTC),지역 ID,지역 이름,지역 레벨,소요 시간(초),사망,포털\n";
pub const MAX_RECENT_RUNS: usize = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AreaKind {
    Hideout,
    Town,
    Map,
    Side,
    Other,
}

pub fn classify_area(game: Game, area: &AreaId, names: &Names, inside_run: bool) -> AreaKind {
    let id = area.as_str();
    if game == Game::Poe2 && id.starts_with("MapHideout") && id.ends_with("Claimable") {
        return AreaKind::Map;
    }
    if is_hideout(area) {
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
        || (game == Game::Poe2 && id.starts_with("AbyssDepths"))
    {
        return fallback;
    }
    if id.starts_with("Map") {
        AreaKind::Map
    } else if game == Game::Poe2 && id.starts_with('G') {
        AreaKind::Other
    } else {
        fallback
    }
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
}

pub fn parse_map_runs_csv(text: &str) -> Vec<MapRunRecord> {
    text.strip_prefix('\u{feff}')
        .unwrap_or(text)
        .lines()
        .rev()
        .filter_map(parse_map_run_row)
        .take(MAX_RECENT_RUNS)
        .collect()
}

fn parse_map_run_row(line: &str) -> Option<MapRunRecord> {
    let trimmed = line.trim();
    if trimmed.is_empty()
        || trimmed == MAP_RUNS_CSV_HEADER.trim()
        || line.starts_with("시작 시각(UTC),")
    {
        return None;
    }

    let mut rest = Some(line);
    let mut fields = [const { String::new() }; 7];
    for field in &mut fields {
        let (value, next) = parse_csv_field(rest?)?;
        *field = value;
        rest = next;
    }
    if rest.is_some() {
        return None;
    }

    let [
        started_at,
        area_id,
        name,
        level,
        elapsed_secs,
        deaths,
        portals,
    ] = fields;
    Some(MapRunRecord {
        started_at: restore_csv_text(started_at),
        area_id: restore_csv_text(area_id),
        name: restore_csv_text(name),
        level: level.parse().ok()?,
        elapsed_secs: elapsed_secs.parse().ok()?,
        deaths: deaths.parse().ok()?,
        portals: portals.parse().ok()?,
    })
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

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MapTrackerSnapshot {
    pub current: Option<ActiveMapSnapshot>,
    pub stats: MapSessionStats,
    pub recent_runs: Vec<MapRunRecord>,
}

#[derive(PartialEq, Eq)]
enum Location {
    InMap,
    InSide,
    Outside,
}

struct ActiveMap {
    run_generation: u64,
    started_at: String,
    area_id: String,
    seed: Option<u64>,
    name: String,
    awaiting_name: bool,
    level: u32,
    elapsed: Duration,
    deaths: u32,
    portals: u32,
    location: Location,
}

#[derive(Default)]
pub struct MapTracker {
    game: Game,
    active: Option<ActiveMap>,
    completed_instance: Option<(String, u64)>,
    run_generation: u64,
    clock: CampaignClock,
    stats: MapSessionStats,
    recent_runs: Vec<MapRunRecord>,
    history_seeded_or_reset: bool,
    finished_csv: Vec<CampaignCsv>,
}

impl MapTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn for_game(game: Game) -> Self {
        Self {
            game,
            ..Self::default()
        }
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
                match classify_area(self.game, area, names, was_ticking) {
                    AreaKind::Map => {
                        if self
                            .completed_instance
                            .as_ref()
                            .is_some_and(|(id, completed_seed)| {
                                id == area.as_str() && *seed == Some(*completed_seed)
                            })
                        {
                            return changed;
                        }
                        if let Some(active) = self.active.as_mut().filter(|active| {
                            active.area_id == area.as_str() && active.seed == *seed
                        }) {
                            if active.location == Location::Outside {
                                active.portals = active.portals.saturating_add(1);
                                changed = true;
                            }
                            active.location = Location::InMap;
                            active.awaiting_name = false;
                        } else {
                            self.completed_instance = None;
                            self.finalize_active();
                            self.run_generation += 1;
                            self.active = Some(ActiveMap {
                                run_generation: self.run_generation,
                                started_at: stamp(),
                                area_id: area.as_str().to_owned(),
                                seed: *seed,
                                name: names.areas.get(area).map_or_else(
                                    || area.as_str().to_owned(),
                                    |entry| entry.ko.clone(),
                                ),
                                awaiting_name: true,
                                level: *level,
                                elapsed: Duration::ZERO,
                                deaths: 0,
                                portals: 1,
                                location: Location::InMap,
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
                        if let Some(active) = self.active.as_mut() {
                            active.location = Location::InSide;
                            active.awaiting_name = false;
                        }
                        changed
                    }
                    AreaKind::Hideout | AreaKind::Town | AreaKind::Other => {
                        if let Some(active) = &mut self.active {
                            active.location = Location::Outside;
                            active.awaiting_name = false;
                        }
                        self.clock.stop();
                        changed || was_ticking
                    }
                }
            }
            LogEvent::AreaEntered { name } => {
                let name = name.trim();
                let Some(active) = self.active.as_mut().filter(|active| active.awaiting_name)
                else {
                    return false;
                };
                active.awaiting_name = false;
                if name.is_empty() || active.name == name {
                    return false;
                }
                active.name = name.to_owned();
                true
            }
            LogEvent::PlayerDeath => {
                let Some(active) = self
                    .active
                    .as_mut()
                    .filter(|active| active.location != Location::Outside)
                else {
                    return false;
                };
                let previous = active.deaths;
                active.deaths = previous.saturating_add(1);
                active.deaths != previous
            }
            LogEvent::PermanentReward { .. }
            | LogEvent::LevelUp { .. }
            | LogEvent::WebRoot { .. } => false,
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
            active.awaiting_name = false;
        }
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
        self.completed_instance = active.seed.map(|seed| (active.area_id.clone(), seed));
        self.finish_active(now, foreground, input_age)
    }

    fn finalize_active(&mut self) -> bool {
        let Some(active) = self.active.take() else {
            return false;
        };
        self.clock.stop();
        let run = MapRunRecord {
            started_at: active.started_at,
            area_id: active.area_id,
            name: active.name,
            level: active.level,
            elapsed_secs: active.elapsed.as_secs(),
            deaths: active.deaths,
            portals: active.portals,
        };
        let stats = &mut self.stats;
        stats.completed_runs = stats.completed_runs.saturating_add(1);
        stats.total_secs = stats.total_secs.saturating_add(run.elapsed_secs);
        stats.avg_secs = stats.total_secs / u64::from(stats.completed_runs);
        stats.total_deaths = stats.total_deaths.saturating_add(run.deaths);
        stats.total_portals = stats.total_portals.saturating_add(run.portals);
        self.finished_csv.push(CampaignCsv {
            header: MAP_RUNS_CSV_HEADER.to_owned(),
            row: format!(
                "\"{}\",\"{}\",\"{}\",{},{},{},{}\n",
                escape_csv(&run.started_at),
                escape_csv(&run.area_id),
                escape_csv(&run.name),
                run.level,
                run.elapsed_secs,
                run.deaths,
                run.portals,
            ),
        });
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
        self.history_seeded_or_reset = true;
    }

    pub fn seed_history(&mut self, mut runs: Vec<MapRunRecord>) -> bool {
        if self.history_seeded_or_reset || !self.recent_runs.is_empty() || runs.is_empty() {
            return false;
        }
        runs.truncate(MAX_RECENT_RUNS);
        self.recent_runs = runs;
        self.history_seeded_or_reset = true;
        true
    }

    pub fn take_finished_csv(&mut self) -> Vec<CampaignCsv> {
        std::mem::take(&mut self.finished_csv)
    }

    pub fn snapshot(&self) -> MapTrackerSnapshot {
        MapTrackerSnapshot {
            current: self.active.as_ref().map(|active| ActiveMapSnapshot {
                generation: active.run_generation,
                area_id: active.area_id.clone(),
                name: active.name.clone(),
                level: active.level,
                elapsed_secs: active.elapsed.as_secs(),
                deaths: active.deaths,
                portals: active.portals,
                active: active.location != Location::Outside,
            }),
            stats: self.stats.clone(),
            recent_runs: self.recent_runs.clone(),
        }
    }
}

fn escape_csv(text: &str) -> String {
    let mut sanitized = text.replace(['\r', '\n'], " ");
    if starts_with_csv_formula(&sanitized) {
        sanitized.insert(0, '\'');
    }
    sanitized.replace('"', "\"\"")
}

fn restore_csv_text(mut text: String) -> String {
    if text.strip_prefix('\'').is_some_and(starts_with_csv_formula) {
        text.remove(0);
    }
    text
}

fn starts_with_csv_formula(text: &str) -> bool {
    text.trim_start_matches(|c: char| c.is_whitespace() || c.is_control())
        .starts_with(['=', '+', '-', '@'])
}
