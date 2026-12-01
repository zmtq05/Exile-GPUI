use std::fmt;

use crate::game::Game;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct PatchVersion(pub Vec<u32>);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PatchError {
    #[error("패치 번호는 숫자 2개 이상이어야 합니다")]
    TooFewParts,
    #[error("패치 번호에 숫자가 아닌 부분이 있습니다: {0}")]
    NotNumber(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatchMatch {
    Same,
    HotfixOnly,
    DifferentMinor,
}

impl PatchVersion {
    pub fn parse(s: &str) -> Result<PatchVersion, PatchError> {
        let parts = s
            .split('.')
            .map(|p| {
                if !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) {
                    p.parse::<u32>()
                        .map_err(|_| PatchError::NotNumber(p.to_owned()))
                } else {
                    Err(PatchError::NotNumber(p.to_owned()))
                }
            })
            .collect::<Result<Vec<_>, _>>();
        // 숫자가 아닌 조각은 자리 수 부족보다 먼저 알린다.
        let parts = parts?;
        if parts.len() < 2 {
            return Err(PatchError::TooFewParts);
        }
        Ok(PatchVersion(parts))
    }

    /// (메이저, 마이너). 리그 구분에 쓴다.
    pub fn league(&self) -> (u32, u32) {
        (self.0[0], self.0[1])
    }
}

impl fmt::Display for PatchVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, n) in self.0.iter().enumerate() {
            if i > 0 {
                f.write_str(".")?;
            }
            write!(f, "{n}")?;
        }
        Ok(())
    }
}

pub fn compare(game: Game, pack: &PatchVersion, log: &PatchVersion) -> PatchMatch {
    if pack == log {
        return PatchMatch::Same;
    }
    let same_league = match game {
        Game::Poe1 => pack.league() == log.league(),
        // PoE2 국제 CDN(0.5.5.10)과 카카오 로그(4.5.5.4)는 첫 번째 숫자가 다르다.
        // 첫 숫자를 무시하고 (둘째, 셋째)로 비교한다.
        Game::Poe2 => pack.0.get(1..3) == log.0.get(1..3),
    };
    if same_league {
        PatchMatch::HotfixOnly
    } else {
        PatchMatch::DifferentMinor
    }
}
