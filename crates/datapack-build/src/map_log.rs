mod evidence;

use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::hash::Hash;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow, ensure};
use clap::Args;
use exile_core::datapack::Names;
use exile_core::game::Game;
use exile_core::log::tail::{FileIdentity, MAX_PARTIAL, TailState};
use exile_core::log::{LogEvent, parse_line};
use exile_core::map_tracker::{AreaKind, MapTracker, classify_area};
use serde::Serialize;

#[derive(Debug, Args)]
pub(super) struct AnalyzeMapLog {
    /// 직접 지정한 로컬 로그 한 개.
    input: PathBuf,
    /// 새로 만들 JSON 파일. 기존 파일은 덮어쓰지 않는다.
    output: PathBuf,
    /// 해당 게임 데이터 팩의 game/names.json. 마을 분류와 이름 비교에 쓴다.
    #[arg(long)]
    names: Option<PathBuf>,
    /// 첫 물리 줄 번호. 빈 줄을 포함해 1부터 센다.
    #[arg(long, default_value_t = 1)]
    from_line: u64,
    /// 마지막으로 포함할 물리 줄 번호.
    #[arg(long)]
    to_line: Option<u64>,
    /// 이 이벤트 번호(n) 직후 현재 판을 수동 종료했다고 가정해 별도로 재생한다.
    #[arg(long)]
    finish_after: Option<usize>,
}

// Only the following closed types cross the output boundary. Never serialize a
// LogEvent, a tracker snapshot, a path, or the tables used to assign IDs.
#[derive(Serialize)]
struct Report {
    version: u8,
    game: Game,
    names_loaded: bool,
    oversized_lines: u64,
    trailing_partial: bool,
    order_matches: Vec<evidence::OrderMatch>,
    finish_probe: Option<FinishProbe>,
    events: Vec<Observation>,
}

#[derive(Serialize)]
struct FinishProbe {
    after: usize,
    finished_run: u64,
    next_map: Option<NextMap>,
}

#[derive(Serialize)]
struct NextMap {
    n: usize,
    run: Option<u64>,
}

#[derive(Serialize)]
struct Observation {
    n: usize,
    run: Option<u64>,
    #[serde(flatten)]
    event: Event,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Event {
    Generated {
        #[serde(with = "Zone")]
        zone: AreaKind,
        area_id: usize,
        level_id: usize,
        seed_id: Option<usize>,
        expected_name_id: Option<usize>,
        fresh: bool,
    },
    Entered {
        name_id: Option<usize>,
        renamed: bool,
    },
    Login,
}

impl Event {
    fn is_map(&self) -> bool {
        matches!(
            self,
            Self::Generated {
                zone: AreaKind::Map,
                ..
            }
        )
    }
}

#[derive(Serialize)]
#[serde(remote = "AreaKind", rename_all = "snake_case")]
enum Zone {
    Hideout,
    Town,
    Map,
    Side,
    Other,
}

fn number<T: Eq + Hash>(table: &mut HashMap<T, usize>, value: T) -> usize {
    let next = table.len() + 1;
    *table.entry(value).or_insert(next)
}

impl AnalyzeMapLog {
    pub(super) fn run(self, game: Game) -> Result<()> {
        ensure!(
            self.from_line > 0 && self.to_line.is_none_or(|end| end >= self.from_line),
            "줄 범위는 1부터 시작하며 끝은 시작 이상이어야 합니다"
        );
        let report = self.analyze(game)?;
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut output = BufWriter::new(
            options
                .open(self.output)
                .map_err(|_| anyhow!("출력 파일을 만들 수 없습니다. 새 파일 경로를 지정하세요"))?,
        );
        serde_json::to_writer_pretty(&mut output, &report)
            .map_err(|_| anyhow!("분석 결과를 쓰지 못했습니다"))?;
        output
            .write_all(b"\n")
            .and_then(|()| output.flush())
            .map_err(|_| anyhow!("분석 결과를 쓰지 못했습니다"))?;
        println!(
            "이벤트 {}건과 반례의 순서에 맞는 구간 {}건을 기록했습니다",
            report.events.len(),
            report.order_matches.len()
        );
        Ok(())
    }

    fn analyze(&self, game: Game) -> Result<Report> {
        let names: Names = if let Some(path) = &self.names {
            let file = File::open(path).map_err(|_| anyhow!("이름 표를 열 수 없습니다"))?;
            serde_json::from_reader(BufReader::new(file))
                .map_err(|_| anyhow!("데이터 팩의 이름 표를 읽을 수 없습니다"))?
        } else {
            Names::default()
        };
        let mut tracker = MapTracker::for_game(game);
        let mut replay = self.finish_after.map(|_| MapTracker::for_game(game));
        let mut finish_probe: Option<FinishProbe> = None;
        let now = Instant::now();
        let mut areas = HashMap::new();
        let mut levels = HashMap::new();
        let mut seeds = HashMap::new();
        let mut labels = HashMap::new();
        let mut name_id = |name: &str| {
            let name = name.trim();
            (!name.is_empty()).then(|| number(&mut labels, name.to_owned()))
        };
        let mut events = Vec::new();
        let (oversized_lines, trailing_partial) = self.scan(|input| {
            let apply = |tracker: &mut MapTracker| {
                tracker.on_log(&input, &names, now, true, Some(Duration::ZERO), String::new)
            };
            let event = match &input {
                LogEvent::AreaGenerated { level, area, seed } => {
                    let zone = classify_area(game, area, &names, tracker.is_ticking());
                    let before = tracker.active_run();
                    apply(&mut tracker);
                    tracker.take_run_changes();
                    Event::Generated {
                        zone,
                        area_id: number(&mut areas, area.clone()),
                        level_id: number(&mut levels, *level),
                        seed_id: seed.map(|s| number(&mut seeds, s)),
                        expected_name_id: names
                            .areas
                            .get(area)
                            .and_then(|entry| name_id(&entry.ko)),
                        fresh: tracker.active_run() != before,
                    }
                }
                LogEvent::AreaEntered { name } => Event::Entered {
                    name_id: name_id(name),
                    renamed: apply(&mut tracker),
                },
                LogEvent::LoginServerConnected => {
                    apply(&mut tracker);
                    Event::Login
                }
                LogEvent::LevelUp { .. }
                | LogEvent::PlayerDeath { .. }
                | LogEvent::PermanentReward { .. }
                | LogEvent::NpcDialogue { .. }
                | LogEvent::WebRoot { .. }
                | LogEvent::HideoutSpawned
                | LogEvent::InfamousMercenary
                | LogEvent::GraftbloodWarning => return,
            };
            let n = events.len() + 1;
            // The manual command is absent from the log. Keep the observed
            // run and name changes independent of the hypothetical replay.
            if let Some(other) = &mut replay {
                apply(other);
                other.take_run_changes();
                if self.finish_after == Some(n)
                    && let Some(run) = other.active_run()
                    && other.finish_active_generation(run, now, true, Some(Duration::ZERO))
                {
                    finish_probe = Some(FinishProbe {
                        after: n,
                        finished_run: run,
                        next_map: None,
                    });
                } else if let Some(probe) = &mut finish_probe
                    && event.is_map()
                {
                    probe.next_map = Some(NextMap {
                        n,
                        run: other.active_run(),
                    });
                    replay = None;
                }
            }
            events.push(Observation {
                n,
                run: tracker.active_run(),
                event,
            });
        })?;
        ensure!(
            self.finish_after.is_none() || finish_probe.is_some(),
            "수동 종료를 가정할 위치로 진행 중인 판이 있는 이벤트 번호(n)를 지정하세요"
        );
        Ok(Report {
            version: 1,
            game,
            names_loaded: self.names.is_some(),
            oversized_lines,
            trailing_partial,
            order_matches: evidence::order_matches(&events),
            finish_probe,
            events,
        })
    }

    fn scan(&self, mut observe: impl FnMut(LogEvent)) -> Result<(u64, bool)> {
        let mut file =
            File::open(&self.input).map_err(|_| anyhow!("입력 로그를 열 수 없습니다"))?;
        let metadata = file
            .metadata()
            .map_err(|_| anyhow!("입력 로그의 크기를 읽을 수 없습니다"))?;
        ensure!(metadata.is_file(), "입력에는 일반 파일을 지정하세요");
        // Stop at the initial EOF even if the client keeps appending.
        let mut remaining = metadata.len();
        let mut buffer = vec![0; MAX_PARTIAL];
        let mut tail = TailState::at_end(
            FileIdentity {
                volume: 0,
                index: 0,
            },
            0,
        );
        let mut line = 1;
        let mut oversized = 0;
        let mut partial = false;
        while remaining > 0 {
            let size = remaining.min(buffer.len() as u64) as usize;
            file.read_exact(&mut buffer[..size])
                .map_err(|_| anyhow!("입력 로그를 끝까지 읽지 못했습니다"))?;
            remaining -= size as u64;
            for segment in buffer[..size].split_inclusive(|&b| b == b'\n') {
                let complete = segment.ends_with(b"\n");
                if line >= self.from_line {
                    partial = !complete;
                    let chunk = tail.on_bytes(segment);
                    oversized += u64::from(chunk.oversized);
                    for message in chunk.lines {
                        if let Some(event) = parse_line(&message) {
                            observe(event);
                        }
                    }
                }
                if complete {
                    if self.to_line == Some(line) {
                        return Ok((oversized, partial));
                    }
                    line += 1;
                }
            }
        }
        Ok((oversized, partial))
    }
}
