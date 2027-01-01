use serde::{Deserialize, Serialize};

use crate::game::Game;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Bandit {
    None,
    Alira,
    Kraityn,
    Oak,
}

impl Bandit {
    /// 경로 변환기가 단계 ID를 계산할 때도 이 순서를 쓴다.
    pub const ALL: [Self; 4] = [Self::None, Self::Alira, Self::Kraityn, Self::Oak];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Conditions {
    pub bandit: Bandit,
    pub league_start: bool,
    pub library: bool,
    #[serde(default)]
    pub optionals: bool,
}

impl Conditions {
    pub fn requires_progress_reset(self, previous: Self) -> bool {
        Self {
            optionals: previous.optionals,
            ..self
        } != previous
    }
}

impl Default for Conditions {
    fn default() -> Self {
        Self {
            bandit: Bandit::None,
            league_start: true,
            library: false,
            optionals: false,
        }
    }
}

/// 단계의 `when` 표. 비어 있는 항목은 "상관없음"이고, 적힌 항목은 모두 맞아야 한다.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct When {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bandit: Option<Vec<Bandit>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub league_start: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub library: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub optionals: Option<bool>,
}

impl When {
    pub fn matches(&self, c: &Conditions) -> bool {
        self.bandit.as_ref().is_none_or(|b| b.contains(&c.bandit))
            && self.league_start.is_none_or(|v| v == c.league_start)
            && self.library.is_none_or(|v| v == c.library)
            && self.optionals.is_none_or(|v| v == c.optionals)
    }
}

/// 조건 32가지 전부. `optionals`(`false, true`) 안에서 밴딧(`None, Alira, Kraityn, Oak`),
/// `league_start`(`true, false`), `library`(`false, true`) 순서.
pub fn all_combinations() -> [Conditions; 32] {
    std::array::from_fn(|i| Conditions {
        bandit: Bandit::ALL[(i / 4) % Bandit::ALL.len()],
        league_start: (i / 2) % 2 == 0,
        library: i % 2 == 1,
        optionals: i >= 16,
    })
}

pub(crate) fn combinations_for(
    all: &[Conditions],
    game: Game,
    uses_optionals: bool,
) -> impl Iterator<Item = &Conditions> + Clone {
    all.iter().filter(move |c| {
        (uses_optionals || !c.optionals)
            && (game == Game::Poe1 || (c.bandit == Bandit::None && !c.library))
    })
}
