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

    /// The first two numbers, which name a PoE1 league. Compare leagues of either game with
    /// [`Self::league_numbers`].
    pub fn league(&self) -> (u32, u32) {
        (self.0[0], self.0[1])
    }

    /// The numbers that name a league: two in PoE1, up to three in PoE2. [`compare`] treats
    /// versions with equal league numbers as hotfixes of one league.
    pub fn league_numbers(&self, game: Game) -> &[u32] {
        let parts = match game {
            Game::Poe1 => 2,
            Game::Poe2 => 3,
        };
        &self.0[..parts.min(self.0.len())]
    }

    /// [`Self::league_numbers`] joined with dots.
    pub fn league_label(&self, game: Game) -> String {
        PatchVersion(self.league_numbers(game).to_vec()).to_string()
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
    // PoE2 1.0부터는 국제판과 카카오 모두 앞 세 숫자가 같아야 핫픽스다.
    if pack.league_numbers(game) == log.league_numbers(game) {
        PatchMatch::HotfixOnly
    } else {
        PatchMatch::DifferentMinor
    }
}
