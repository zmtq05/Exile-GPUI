#![cfg_attr(
    not(test),
    warn(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable,
        clippy::exit,
    )
)]

pub mod acquire;
pub mod anoints;
pub mod app_release;
mod archive;
pub mod chat_macros;
pub mod cheatsheets;
pub mod colored_text;
pub mod datapack;
pub mod detect;
pub mod diag_bundle;
pub mod essence;
pub mod game;
pub mod game_config;
pub mod gem_cut;
pub mod gem_links;
pub mod geometry;
pub mod guide;
pub mod guide_fade;
pub mod http_identity;
pub mod ids;
pub mod input;
pub mod item_icons;
pub mod item_info;
pub mod item_menu;
pub mod item_text;
pub mod lab;
pub mod layouts;
pub mod log;
pub mod map_events;
pub mod map_info;
pub mod map_regex;
pub mod map_tracker;
pub mod names;
pub mod notepad;
pub mod number;
pub mod patch;
pub mod paths;
pub mod permanent_bonuses;
pub mod pob;
pub mod progress;
pub mod regex;
pub mod replay;
pub mod rune_ninja;
pub mod search_strings;
pub mod settings;
pub mod stash_ninja;
pub mod state;
pub mod timer;
pub mod tree;
pub mod typed_text;
mod url_encoding;
pub mod xp;

pub use settings::*;

use std::path::{Path, PathBuf};

pub fn sha256_hex(digest: impl Into<[u8; 32]>) -> String {
    use std::fmt::Write as _;

    let mut hash = String::with_capacity(64);
    for byte in digest.into() {
        let _ = write!(hash, "{byte:02x}");
    }
    hash
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiagnosticKind {
    Parse,
    ReadBlocked,
    EmptySection,
    UnknownId,
    DuplicateId,
    DuplicateRewardOffer,
    ConflictingCopies,
    KindMismatch,
    MissingPlaceholder,
    PageTooLong,
}

impl DiagnosticKind {
    pub fn severity(self) -> Severity {
        match self {
            Self::PageTooLong | Self::DuplicateRewardOffer => Severity::Warning,
            Self::Parse
            | Self::ReadBlocked
            | Self::EmptySection
            | Self::UnknownId
            | Self::DuplicateId
            | Self::ConflictingCopies
            | Self::KindMismatch
            | Self::MissingPlaceholder => Severity::Error,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Diagnostic {
    pub file: PathBuf,
    pub line: u32,
    pub column: u32,
    pub severity: Severity,
    pub kind: DiagnosticKind,
    pub message: String,
    pub suggestions: Vec<String>,
}

impl Diagnostic {
    fn from_toml(file: &Path, text: &str, error: toml::de::Error) -> Self {
        let offset = error.span().map_or(0, |span| span.start);
        Self::parse_at(file, text, offset, error.message())
    }

    fn parse_at(file: &Path, text: &str, offset: usize, message: &str) -> Self {
        let (line, column) = line_col(text, offset);
        Self {
            file: file.to_path_buf(),
            line,
            column,
            severity: DiagnosticKind::Parse.severity(),
            kind: DiagnosticKind::Parse,
            message: message.to_owned(),
            suggestions: Vec::new(),
        }
    }
}

/// 1부터 세는 (줄, 열). 열은 그 줄 시작부터의 `char` 수 + 1.
/// 문자 경계가 아니거나 길이를 넘는 `byte_offset`은 가장 가까운 앞 경계로 내린다.
pub fn line_col(text: &str, byte_offset: usize) -> (u32, u32) {
    let before = &text[..text.floor_char_boundary(byte_offset)];
    let line = before.bytes().filter(|&b| b == b'\n').count() as u32 + 1;
    let line_start = before.rfind('\n').map_or(0, |i| i + 1);
    let column = before[line_start..].chars().count() as u32 + 1;
    (line, column)
}

pub(crate) struct LineStarts(Vec<usize>);

impl LineStarts {
    pub(crate) fn new(text: &str) -> Self {
        Self(
            std::iter::once(0)
                .chain(text.match_indices('\n').map(|(offset, _)| offset + 1))
                .collect(),
        )
    }

    pub(crate) fn line_col(&self, text: &str, byte_offset: usize) -> (u32, u32) {
        let end = text.floor_char_boundary(byte_offset);
        let line = self.0.partition_point(|&start| start <= end);
        let column = text[self.0[line - 1]..end].chars().count();
        (line as u32, column as u32 + 1)
    }
}
