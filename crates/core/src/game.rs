//! 지원하는 게임. 앱 시작 때 게임 설치 폴더 등을 보고 정한다.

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

    /// 게임별 폴더, 마지막 감지 파일, 데이터 팩 `meta`에 쓰는 값.
    pub fn token(self) -> &'static str {
        match self {
            Self::Poe1 => "poe1",
            Self::Poe2 => "poe2",
        }
    }

    pub fn from_token(token: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|game| game.token() == token)
    }

    /// 화면에 보이는 이름.
    pub fn label(self) -> &'static str {
        match self {
            Self::Poe1 => "PoE1",
            Self::Poe2 => "PoE2",
        }
    }

    /// 원본 Exile-UI의 판정(`modules/_functions.ahk:13-27`): 실행 파일이 있는 폴더 이름에
    /// `2`나 대소문자 무시 `ii`가 있으면 PoE2로 본다.
    pub fn guess_from_install_dir(dir_name: &str) -> Self {
        let name = dir_name.to_ascii_lowercase();
        if name.contains('2') || name.contains("ii") {
            Self::Poe2
        } else {
            Self::Poe1
        }
    }
}
