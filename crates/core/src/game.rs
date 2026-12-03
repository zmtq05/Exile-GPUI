use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Game {
    #[default]
    Poe1,
    Poe2,
}

impl Game {
    pub const ALL: [Self; 2] = [Self::Poe1, Self::Poe2];

    pub fn token(self) -> &'static str {
        match self {
            Self::Poe1 => "poe1",
            Self::Poe2 => "poe2",
        }
    }

    pub fn from_token(token: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|game| game.token() == token)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Poe1 => "PoE1",
            Self::Poe2 => "PoE2",
        }
    }

    pub fn guess_from_install_dir(dir_name: &str) -> Self {
        let name = dir_name.to_ascii_lowercase();
        if name.contains('2') || name.contains("ii") {
            Self::Poe2
        } else {
            Self::Poe1
        }
    }

    /// 명시적 로그 경로는 알려진 설치 폴더 이름으로만 게임을 판정한다.
    pub(crate) fn from_install_dir_name(dir_name: &str) -> Option<Self> {
        match dir_name.to_ascii_lowercase().replace(' ', "").as_str() {
            "pathofexile" | "pathofexile1" | "poe" | "poe1" => Some(Self::Poe1),
            "pathofexile2" | "pathofexileii" | "poe2" => Some(Self::Poe2),
            _ => None,
        }
    }
}
