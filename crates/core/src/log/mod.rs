use std::time::{Duration, SystemTime};

pub mod parse;
pub mod tail;

pub use parse::{
    DEATH_SUFFIXES, LogEvent, LogTime, has_startup_prefix, parse_line, parse_log_time,
};

const STALE_LOG_GRACE: Duration = Duration::from_secs(60);
const LOG_MTIME_TOLERANCE: Duration = Duration::from_secs(5);

/// 유예 동안 파일이 자라거나 교체되지 않았고, 수정 시각이 허용 오차보다 오래됐는지 판단한다.
pub fn is_stale_log(
    elapsed: Duration,
    activity_seen: bool,
    modified: Option<SystemTime>,
    game_started: Option<SystemTime>,
) -> bool {
    elapsed >= STALE_LOG_GRACE
        && !activity_seen
        && modified
            .zip(game_started)
            .is_some_and(|(modified, started)| {
                started
                    .duration_since(modified)
                    .is_ok_and(|age| age > LOG_MTIME_TOLERANCE)
            })
}
