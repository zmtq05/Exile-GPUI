use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Bandit {
    None,
    Alira,
    Kraityn,
    Oak,
}

/// 가이드 단계가 보이는지 정하는 플레이어 쪽 조건.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Conditions {
    pub bandit: Bandit,
    pub league_start: bool,
    pub library: bool,
}

impl Default for Conditions {
    fn default() -> Self {
        Self {
            bandit: Bandit::None,
            league_start: true,
            library: false,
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
}

impl When {
    pub fn matches(&self, c: &Conditions) -> bool {
        self.bandit.as_ref().is_none_or(|b| b.contains(&c.bandit))
            && self.league_start.is_none_or(|v| v == c.league_start)
            && self.library.is_none_or(|v| v == c.library)
    }
}

/// 조건 16가지 전부. 순서: 밴딧(`None, Alira, Kraityn, Oak`) 바깥,
/// 그 안에 `league_start`(`true, false`), 그 안에 `library`(`false, true`).
pub fn all_combinations() -> [Conditions; 16] {
    const BANDITS: [Bandit; 4] = [Bandit::None, Bandit::Alira, Bandit::Kraityn, Bandit::Oak];
    std::array::from_fn(|i| Conditions {
        bandit: BANDITS[i / 4],
        league_start: (i / 2) % 2 == 0,
        library: i % 2 == 1,
    })
}
