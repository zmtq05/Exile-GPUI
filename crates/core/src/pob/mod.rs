//! Offline PoB input decoding and pobb.in link classification.
//!
//! Network acquisition and XML interpretation belong to the caller.

pub mod decode;
pub mod link;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NetworkFailure {
    Timeout,
    Transport,
    Http(u16),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PobError {
    #[error("PoB 입력이 비어 있습니다")]
    Empty,
    #[error("pobb.in 링크가 아닙니다")]
    InvalidLink,
    #[error("링크에서 코드를 받지 못함, 코드를 직접 붙여넣어 주세요")]
    Network(NetworkFailure),
    #[error("pobb.in 링크를 찾지 못했습니다")]
    NotFound,
    #[error("PoB 크기 제한 {limit}바이트를 초과했습니다")]
    TooLarge { limit: usize },
    #[error("PoB base64 코드의 바이트 위치 {offset}이 잘못되었습니다")]
    Base64 { offset: usize },
    #[error("PoB zlib 코드를 풀지 못했습니다")]
    Zlib,
    // Parser messages may contain private XML, so display only the location.
    #[error("PoB XML을 해석하지 못했습니다 (줄 {line}, 열 {column})")]
    Xml {
        line: u32,
        column: u32,
        message: String,
    },
    #[error("옛 PoB 형식은 지원하지 않습니다. 현재 PoB Community에서 다시 내보내 주세요")]
    NoSkillSet,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PobbinRef {
    pub user: Option<String>,
    pub id: String,
}
