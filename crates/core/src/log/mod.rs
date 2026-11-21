//! 클라이언트 로그 해석.

pub mod parse;
pub mod tail;

pub use parse::{LogEvent, LogTime, parse_line, parse_log_time};
