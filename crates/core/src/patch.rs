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
        let parts = parts?;
        if parts.len() < 2 {
            return Err(PatchError::TooFewParts);
        }
        Ok(PatchVersion(parts))
    }

    pub fn league(&self) -> (u32, u32) {
        (self.0[0], self.0[1])
    }

    /// The numbers that name a league, matching [`compare`]: two in PoE1, up to three in PoE2.
    pub fn league_label(&self, game: Game) -> String {
        let parts = match game {
            Game::Poe1 => 2,
            Game::Poe2 => 3,
        };
        PatchVersion(self.0.iter().take(parts).copied().collect()).to_string()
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
        // PoE2 1.0부터는 국제판과 카카오 모두 앞 세 숫자가 같아야 핫픽스다.
        Game::Poe2 => pack
            .0
            .get(..3)
            .zip(log.0.get(..3))
            .is_some_and(|(a, b)| a == b),
    };
    if same_league {
        PatchMatch::HotfixOnly
    } else {
        PatchMatch::DifferentMinor
    }
}
