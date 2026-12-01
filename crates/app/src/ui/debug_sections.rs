//! 디버그 패널의 내용. GPUI 없이 값에서 묶음·줄·표를 만들고, 그리는 쪽은 이 결과만 읽는다.
//!
//! 정보 하나를 더하려면 [`DebugInputs`]에 값 하나를 더하고 아래 묶음 함수에 줄 하나를 더한다.
//! 개인정보(경로 안 사용자 이름, 캐릭터명, 채팅)는 입력에 넣지 않는다.
use std::collections::VecDeque;

use exile_core::detect::CaptureContext;
use exile_core::input::OmniProfile;
use exile_core::log::LogTime;
use exile_platform::hook::{InputRecord, StatsSnapshot};

use crate::omni::{DetectOutcome, LastDetect};

/// 최근 입력 표에 보이는 줄 수.
pub const RECENT_INPUTS: usize = 20;
const DAY_MS: u32 = 86_400_000;
const NONE: &str = "—";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DebugTone {
    Normal,
    Good,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DebugRow {
    pub label: &'static str,
    pub value: String,
    pub tone: DebugTone,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DebugSection {
    pub rows: Vec<DebugRow>,
}

/// 최근 입력 표. 열 정의와 줄 값을 같은 입력에서 만든다.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputTable {
    pub columns: [&'static str; 5],
    pub rows: Vec<[String; 5]>,
}

/// `hook::tick_ms`(부팅 뒤 32비트 밀리초)와 같은 시점의 로컬 시각.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DebugClock {
    /// 로컬 자정부터의 밀리초.
    pub ms_of_day: u32,
    pub tick: u32,
}

pub struct DebugInputs<'a> {
    pub hook: Option<StatsSnapshot>,
    pub key_start_error: Option<&'a str>,
    pub game_foreground: bool,
    pub log_paused: bool,
    pub log_status: &'static str,
    pub force_redraw: bool,
    pub omni_profile: OmniProfile,
    pub screen: Option<&'a CaptureContext>,
    pub last_detect: Option<&'a LastDetect>,
    pub area: Option<&'a str>,
    pub step: &'a str,
    pub max_step: &'a str,
    pub page_area: Option<&'a str>,
    pub last_log_line: Option<LogTime>,
    /// 오래된 것이 앞이다.
    pub records: &'a VecDeque<InputRecord>,
    pub clock: DebugClock,
    /// 표시할 때만 부른다(훅 콜백이 아니다).
    pub key_name: fn(u16) -> String,
}

fn row(label: &'static str, value: impl Into<String>, tone: DebugTone) -> DebugRow {
    DebugRow {
        label,
        value: value.into(),
        tone,
    }
}

fn plain(label: &'static str, value: impl Into<String>) -> DebugRow {
    row(label, value, DebugTone::Normal)
}

fn text_or_none(value: Option<&str>) -> String {
    value.unwrap_or(NONE).to_owned()
}

fn yes_no(value: bool) -> &'static str {
    if value { "예" } else { "아니요" }
}

/// 상태, 화면·감지, 진행 묶음. 최근 입력은 [`recent_inputs`]가 만든다.
pub fn debug_sections(inputs: &DebugInputs) -> Vec<DebugSection> {
    vec![
        DebugSection {
            rows: status_rows(inputs),
        },
        DebugSection {
            rows: screen_rows(inputs),
        },
        DebugSection {
            rows: progress_rows(inputs),
        },
    ]
}

fn status_rows(inputs: &DebugInputs) -> Vec<DebugRow> {
    let hook = inputs.hook.as_ref();
    let watch = match hook {
        None if let Some(error) = inputs.key_start_error => row(
            "키 입력 감시",
            format!("● 연결 실패 ({error})"),
            DebugTone::Error,
        ),
        None => plain("키 입력 감시", NONE),
        Some(StatsSnapshot {
            last_install_error: Some(error),
            ..
        }) => row(
            "키 입력 감시",
            format!("● 연결 실패 (오류 {error})"),
            DebugTone::Error,
        ),
        Some(_) => row("키 입력 감시", "● 연결됨", DebugTone::Good),
    };
    let missed = match hook {
        None => plain("놓친 입력", NONE),
        Some(stats) => {
            let missed = u64::from(stats.overflow) + u64::from(stats.passthrough);
            row(
                "놓친 입력",
                format!("{missed}개"),
                if missed == 0 {
                    DebugTone::Normal
                } else {
                    DebugTone::Error
                },
            )
        }
    };
    let mode = match hook {
        None => plain("입력 모드", NONE),
        Some(stats) => plain(
            "입력 모드",
            format!(
                "{} · 마우스 감시 {}",
                if stats.wheel_active {
                    "휠 넘기기"
                } else {
                    "기본"
                },
                if stats.mouse_hook_installed {
                    "연결됨"
                } else {
                    "꺼짐"
                }
            ),
        ),
    };
    let omni = plain(
        "omni-key 방식",
        match inputs.omni_profile {
            OmniProfile::ShortLong => "길게 구분",
            OmniProfile::Immediate => "바로",
        },
    );
    let foreground = row(
        "게임 전경",
        yes_no(inputs.game_foreground),
        if inputs.game_foreground {
            DebugTone::Good
        } else {
            DebugTone::Normal
        },
    );
    let log = plain(
        "로그",
        format!(
            "{} · {} · 강제 다시 그리기 {}",
            inputs.log_status,
            if inputs.log_paused {
                "멈춤"
            } else {
                "읽는 중"
            },
            if inputs.force_redraw { "켬" } else { "끔" }
        ),
    );
    vec![watch, missed, mode, omni, foreground, log]
}

fn screen_rows(inputs: &DebugInputs) -> Vec<DebugRow> {
    let screen = inputs.screen.map_or_else(
        || NONE.to_owned(),
        |context| {
            format!(
                "{}×{} · {}% · {} · {:?}",
                context.client_size.0,
                context.client_size.1,
                (context.scale * 100.).round(),
                if context.hdr { "HDR" } else { "SDR" },
                context.method
            )
        },
    );
    let detect = inputs.last_detect.map_or_else(
        || NONE.to_owned(),
        |last| {
            format!(
                "{} · {}",
                ms_of_day_label(last.at_ms_of_day),
                outcome_label(&last.outcome)
            )
        },
    );
    vec![plain("게임 화면", screen), plain("마지막 감지", detect)]
}

fn outcome_label(outcome: &DetectOutcome) -> String {
    match outcome {
        DetectOutcome::List(name) => name.clone(),
        DetectOutcome::NotFound => "감지 실패".into(),
        DetectOutcome::NeedsCalibration(names) => format!("보정 필요: {}", names.join(", ")),
        DetectOutcome::CaptureError => "캡처 오류".into(),
    }
}

fn progress_rows(inputs: &DebugInputs) -> Vec<DebugRow> {
    vec![
        plain("지역", text_or_none(inputs.area)),
        plain(
            "단계",
            format!("{} / 최대 {}", inputs.step, inputs.max_step),
        ),
        plain("페이지 지역", text_or_none(inputs.page_area)),
        plain(
            "마지막 로그 줄",
            inputs.last_log_line.map_or(NONE.to_owned(), log_time_label),
        ),
    ]
}

/// 최신 순 [`RECENT_INPUTS`]줄.
pub fn recent_inputs(inputs: &DebugInputs) -> InputTable {
    let rows = inputs
        .records
        .iter()
        .rev()
        .take(RECENT_INPUTS)
        .map(|record| {
            [
                time_of_day_label(inputs.clock, record.time),
                (inputs.key_name)(record.index),
                if record.pressed { "누름" } else { "뗌" }.to_owned(),
                yes_no(record.consumed).to_owned(),
                record.action.map_or(NONE.to_owned(), |action| {
                    use exile_core::input::ActionPhase::{Long, Short};
                    match action.phase {
                        Short | Long => format!("{:?} ({:?})", action.key, action.phase),
                        _ => format!("{:?}", action.key),
                    }
                }),
            ]
        })
        .collect();
    InputTable {
        columns: ["시각", "키", "", "막음", "동작"],
        rows,
    }
}

/// 입력 기록의 tick을 지금 시각 기준의 로컬 `HH:MM:SS.mmm`으로 바꾼다. 32비트 tick이 한 바퀴
/// 돌아도 `wrapping_sub`의 차이가 맞고, 자정 앞의 시각은 전날 밤으로 접는다.
pub fn time_of_day_label(clock: DebugClock, record_tick: u32) -> String {
    let age = clock.tick.wrapping_sub(record_tick) % DAY_MS;
    ms_of_day_label((clock.ms_of_day % DAY_MS + DAY_MS - age) % DAY_MS)
}

fn ms_of_day_label(ms: u32) -> String {
    let (hour, minute, second) = (ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60);
    format!("{hour:02}:{minute:02}:{second:02}.{:03}", ms % 1000)
}

/// 게임 로그 줄의 시각. 날짜는 입력 표와 맞춰 보는 데 필요하지 않아 뺀다.
pub fn log_time_label(time: LogTime) -> String {
    format!("{:02}:{:02}:{:02}", time.hour, time.minute, time.second)
}

/// 값 열에 쓸 고정폭 글꼴. 설치된 첫 후보이고, 하나도 없으면 `None`(패널 글꼴을 그대로 쓴다).
pub fn mono_family(installed: impl Fn(&str) -> bool) -> Option<&'static str> {
    ["Consolas", "Courier New"]
        .into_iter()
        .find(|name| installed(name))
}
