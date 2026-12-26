use super::*;
use exile_core::{
    guide::Bandit, permanent_bonuses::RewardKind, state::to_json_bytes, timer::CampaignTimer,
};

const TOWN: &str = "1_1_town";
/// PoE2에서 `TOWN` 대신 쓴다. 여기서 얻는 영구 보너스가 `BONUS`다.
const REWARD_TOWN: &str = "G4_4_1";
const BONUS: &str = "navali";
const END: &str = "endgame";
const RAW: &str = r#"<PathOfBuilding><Build className="Shadow" bandit="Alira"/><Skills activeSkillSet="1"><SkillSet id="1"/></Skills></PathOfBuilding>"#;

#[derive(Clone, Copy, Debug)]
enum Event {
    Login,
    Pause,
    Area,
    Finish,
    Own,
    Other,
    Reward,
    OwnReward,
    OtherReward,
    Edit,
    Import,
    DeleteActive,
    DeleteOther,
    Reuse,
    Select,
}
use Event::*;

/// 영구 보너스는 PoE2에만, 캠페인 완료와 PoB 재등록의 위치 조정은 PoE1 자료에만 있다.
fn events(game: Game) -> &'static [Event] {
    match game {
        Game::Poe1 => &[
            Login,
            Pause,
            Area,
            Finish,
            Own,
            Other,
            Edit,
            Import,
            DeleteActive,
            DeleteOther,
            Reuse,
            Select,
        ],
        Game::Poe2 => &[
            Login,
            Pause,
            Area,
            Own,
            Other,
            Reward,
            OwnReward,
            OtherReward,
            Edit,
            Select,
        ],
    }
}

fn town(game: Game) -> &'static str {
    match game {
        Game::Poe1 => TOWN,
        Game::Poe2 => REWARD_TOWN,
    }
}

fn name(slot: u8) -> String {
    format!("Fixture{slot}")
}

fn timer(finished: bool) -> CampaignTimer {
    let mut timer = CampaignTimer::default();
    timer.start(|| "fixture".into());
    timer.elapse(Duration::from_secs(5));
    for act in 2..=if finished { 11 } else { 10 } {
        timer.enter_area(Game::Poe1, act, false);
    }
    timer
}

#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq)]
struct Position {
    town: bool,
    area: Option<&'static str>,
    finished: bool,
    bonus: bool,
}

#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq)]
struct Slot {
    position: Position,
    imported: bool,
    bound: bool,
    level: bool,
    timer: bool,
}

impl Slot {
    fn state(self, n: u8) -> SlotState {
        let mut state = SlotState::default();
        if self.bound {
            state.character_name = name(n);
        }
        state.last_level = self.level.then_some(7);
        if self.imported {
            state.pob = Some(PobRaw {
                raw: RAW.into(),
                imported_at: "fixture".into(),
            });
            state.skill_set_selection = vec![true];
            state.conditions.bandit = Bandit::Alira;
        }
        if self.timer {
            state.campaign_timer = timer(self.position.finished);
        }
        if self.position.bonus {
            state.permanent_bonuses.insert(BONUS.into());
        }
        state.progress.display.act = 1;
        state.progress.display.step = if self.position.town && !self.imported {
            "a1-003"
        } else {
            "a1-001"
        }
        .into();
        state.progress.max = state.progress.display.clone();
        state.progress.last_area = self.position.area.map(Into::into);
        state
    }

    fn enter(&mut self, area: &'static str) -> bool {
        let changed = self.position.area != Some(area);
        self.position.area = Some(area);
        if changed && area != END && !self.imported {
            self.position.town = true;
        }
        changed
    }
}

#[derive(Clone, Debug, Hash, PartialEq, Eq)]
struct Model {
    slots: BTreeMap<u8, Slot>,
    epochs: [u64; 3],
    active: u8,
    /// 접속할 때의 값과 그 뒤 이름 없이 보상을 얻었는지.
    pending: Option<(Position, bool)>,
    visits: Vec<&'static str>,
    area: Option<&'static str>,
    area_since_login: bool,
    running: bool,
    recorded: bool,
}

impl Model {
    fn new(game: Game) -> Self {
        let timed = game == Game::Poe1;
        Self {
            slots: (1..=3)
                .map(|n| {
                    (
                        n,
                        Slot {
                            bound: true,
                            timer: timed && n == 1,
                            ..Slot::default()
                        },
                    )
                })
                .collect(),
            epochs: [1; 3],
            active: 1,
            pending: Some((Position::default(), false)),
            visits: Vec::new(),
            area: None,
            area_since_login: false,
            running: timed,
            recorded: false,
        }
    }

    fn target(&self, event: Event) -> Option<u8> {
        match event {
            Other | OtherReward => self
                .slots
                .keys()
                .copied()
                .find(|&n| n != self.active && self.slots[&n].bound),
            DeleteOther | Select => self.slots.keys().copied().find(|&n| n != self.active),
            Reuse => (1..=3).find(|n| !self.slots.contains_key(n)),
            Login | Pause | Area | Finish | Own | Reward | OwnReward | Edit | Import
            | DeleteActive => Some(self.active),
        }
    }

    fn step(&mut self, game: Game, event: Event, target: u8) -> Vec<SlotSnapshot> {
        let active = self.active;
        let slot = self.slots.get_mut(&active).unwrap();
        let mut dirty = Vec::new();
        if matches!(
            event,
            Login | Pause | Own | OwnReward | Edit | Select | DeleteActive
        ) {
            self.recorded |= slot.position.finished;
        }
        match event {
            Login | Pause => {
                self.pending = Some((slot.position, false));
                self.visits.clear();
                self.area_since_login = false;
            }
            Area | Finish => {
                let area = if matches!(event, Area) {
                    town(game)
                } else {
                    END
                };
                self.visits.push(area);
                self.area = Some(area);
                self.area_since_login = true;
                if slot.enter(area) {
                    dirty.push(active);
                }
                if area == END && self.running {
                    slot.position.finished = true;
                    self.running = false;
                    self.recorded = self.pending.is_none();
                }
            }
            Own => {
                self.pending = None;
                slot.bound = true;
                slot.level = true;
                dirty.push(active);
            }
            Reward => {
                if self.area == Some(REWARD_TOWN)
                    && let Some((_, rewarded)) = &mut self.pending
                {
                    *rewarded = true;
                }
            }
            OwnReward => self.pending = None,
            Other | OtherReward | Select => {
                let named = !matches!(event, Select);
                if self.running || (named && self.pending.is_some()) {
                    dirty.push(active);
                }
                self.running = false;
                if named {
                    if let Some((before, rewarded)) = self.pending {
                        slot.position = before;
                        let next = self.slots.get_mut(&target).unwrap();
                        for &area in &self.visits {
                            if next.enter(area) {
                                dirty.push(target);
                            }
                        }
                        if rewarded && !std::mem::replace(&mut next.position.bonus, true) {
                            dirty.push(target);
                        }
                    }
                    if self.area_since_login
                        && let Some(area) = self.area
                        && self.slots.get_mut(&target).unwrap().enter(area)
                    {
                        dirty.push(target);
                    }
                }
                self.pending = None;
                self.active = target;
            }
            Edit => {
                self.pending = None;
                if slot.position.town && !slot.imported {
                    dirty.push(active);
                }
                slot.position.town = false;
            }
            Import => {
                slot.imported = true;
                slot.position.town = false;
                dirty.push(active);
            }
            DeleteActive | DeleteOther => {
                self.slots.remove(&target);
                self.epochs[usize::from(target - 1)] += 1;
                if target == active {
                    self.running = false;
                    if self.slots.is_empty() {
                        if target != 1 {
                            self.epochs[0] += 1;
                        }
                        self.slots.insert(1, Slot::default());
                        dirty.push(1);
                    }
                    self.active = *self.slots.keys().next().unwrap();
                    self.pending = Some((self.slots[&self.active].position, false));
                }
            }
            Reuse => {
                if self.slots.len() == 1 {
                    dirty.push(active);
                }
                self.slots.insert(
                    target,
                    Slot {
                        imported: true,
                        bound: true,
                        ..Slot::default()
                    },
                );
                dirty.push(target);
            }
        }
        if matches!(event, Reward | OwnReward | OtherReward) && self.area == Some(REWARD_TOWN) {
            let position = &mut self.slots.get_mut(&target).unwrap().position;
            if !std::mem::replace(&mut position.bonus, true) {
                dirty.push(target);
            }
        }
        if self.pending.is_none() || matches!(event, DeleteActive) {
            self.visits.clear();
        }
        dirty.sort_unstable();
        dirty.dedup();
        dirty
            .into_iter()
            .map(|slot| SlotSnapshot {
                slot,
                epoch: self.epochs[usize::from(slot - 1)],
                bytes: to_json_bytes(&self.slots[&slot].state(slot)),
            })
            .collect()
    }
}

fn apply(s: &mut Session, event: Event, target: u8) {
    match event {
        Login => s.apply_log(&LogEvent::LoginServerConnected, 0),
        Pause => {
            s.toggle_log_pause(Instant::now(), None);
            s.toggle_log_pause(Instant::now(), None);
        }
        Area => observe(s, town(s.game()), 2, 0),
        Reward | OwnReward | OtherReward => s.apply_log(
            &LogEvent::PermanentReward {
                character: (!matches!(event, Reward)).then(|| name(target)),
                kind: RewardKind::MaximumMana,
                delta: 5,
                gained: true,
            },
            0,
        ),
        Finish => observe(s, END, 80, 0),
        Own => s.apply_log(
            &LogEvent::LevelUp {
                character: name(target),
                level: 7,
            },
            0,
        ),
        Other => s.apply_log(
            &LogEvent::PlayerDeath {
                character: name(target),
            },
            0,
        ),
        // 캠페인 타이머 초기화처럼 움직이지 않아도 접속을 확정하는 조작이다.
        Edit => {
            s.confirm_login();
            s.reset_guide_position();
        }
        Select => s.select_slot(target).unwrap(),
        DeleteActive | DeleteOther => s.delete_slot(target).unwrap(),
        Import | Reuse => {
            let new = matches!(event, Reuse);
            let token = s
                .begin_import(if new {
                    ImportTarget::New
                } else {
                    ImportTarget::Current
                })
                .unwrap();
            assert_eq!(token.slot, target);
            let pob = exile_core::pob::xml::parse_xml(RAW.as_bytes(), s.pack()).unwrap();
            assert!(s.finish_import(
                token,
                Ok(ImportedPob {
                    raw: RAW.into(),
                    pob
                }),
                "fixture"
            ));
            if new {
                s.track_character(target, &name(target)).unwrap();
            }
        }
    }
}

fn fixture(game: Game) -> (Arc<DataPack>, Guide) {
    let mut pack = mini_pack();
    pack.meta.game = game;
    let reward_town = pack.names.areas[&AreaId::from(TOWN)].clone();
    pack.names.areas.insert(REWARD_TOWN.into(), reward_town);
    let mut end = pack.names.areas[&AreaId::from(TOWN)].clone();
    end.act = 11;
    end.is_town = false;
    pack.names.areas.insert(END.into(), end);
    let mut guide = valid_guide();
    guide.files.truncate(1);
    guide.files[0].sections.truncate(1);
    let pages = &mut guide.files[0].sections[0].pages;
    pages[1].area = town(game).into();
    pages[1].steps.truncate(1);
    // 재등록하면 마을 단계가 사라져 복구한 위치도 다시 맞춰야 한다.
    pages[1].steps[0].when.bandit = Some(vec![Bandit::None]);
    (Arc::new(pack), guide)
}

fn session(pack: &Arc<DataPack>, guide: &Guide) -> Session {
    let game = pack.meta.game;
    let loaded = Model::new(game)
        .slots
        .into_iter()
        .map(|(n, slot)| {
            (
                n,
                Loaded {
                    value: slot.state(n),
                    writable: true,
                    notices: vec![],
                },
            )
        })
        .collect();
    let bank = SlotBank::new(loaded, 1, pack, guide).unwrap();
    let mut s = Session::new(pack.clone(), guide.clone(), bank, &Settings::default()).unwrap();
    s.set_campaign_timer_enabled(true);
    if game == Game::Poe1 {
        s.toggle_campaign_timer(String::new).unwrap();
    }
    s.reset_log_status();
    s.take_slot_saves();
    s
}

#[test]
fn login_sequences_through_five_events() {
    for game in [Game::Poe1, Game::Poe2] {
        check_sequences(game);
    }
}

fn check_sequences(game: Game) {
    let (pack, guide) = fixture(game);
    let csv = timer(true).csv(Game::Poe1).unwrap();
    let mut queue = std::collections::VecDeque::from([(Model::new(game), vec![])]);
    let mut seen = HashSet::from([Model::new(game)]);
    while let Some((model, prefix)) = queue.pop_front() {
        for &event in events(game) {
            let Some(target) = model.target(event) else {
                continue;
            };
            let mut path = prefix.clone();
            path.push((event, target));
            let mut s = session(&pack, &guide);
            for &(e, n) in &prefix {
                apply(&mut s, e, n);
                s.take_slot_saves();
                s.take_campaign_runs();
            }
            apply(&mut s, event, target);
            let mut next = model.clone();
            let saves = next.step(game, event, target);
            assert_eq!(s.active_slot(), next.active, "{path:?}");
            assert_eq!(
                s.last_observed_area.as_ref().map(AreaId::as_str),
                next.area,
                "{path:?}"
            );
            for n in 1..=3 {
                assert_eq!(
                    s.slot_state(n),
                    next.slots.get(&n).map(|slot| slot.state(n)).as_ref(),
                    "{path:?} slot {n}"
                );
            }
            let rows = s.take_campaign_runs();
            assert_eq!(
                rows.len(),
                usize::from(next.recorded && !model.recorded),
                "{path:?}"
            );
            for row in rows {
                assert_eq!((&row.header, &row.row), (&csv.header, &csv.row), "{path:?}");
            }
            assert_eq!(
                s.campaign_best,
                next.recorded.then(|| vec![5; 10]),
                "{path:?}"
            );
            assert_eq!(s.campaign_timer_running(), next.running, "{path:?}");
            assert_eq!(s.take_slot_saves(), saves, "{path:?}");
            // 너비 우선으로 같은 상태의 가장 짧은 경로만 확장한다.
            if path.len() < 5 && seen.insert(next.clone()) {
                queue.push_back((next, path));
            }
        }
    }
}
