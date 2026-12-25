//! 설정의 만능 키 안내에 놓는 대표 아이템 그림. 이름은 데이터 팩 `icons/`의 파일 이름이다.

use crate::game::Game;

pub const OIL: &str = "item_oil";
pub const EMOTION: &str = "item_emotion";
pub const MAP: &str = "item_map";
pub const WAYSTONE: &str = "item_waystone";
pub const GEM: &str = "item_gem";
pub const UNCUT_GEM: &str = "item_uncut_gem";
pub const ESSENCE: &str = "item_essence";
pub const RING_POE1: &str = "item_ring_poe1";
pub const RING_POE2: &str = "item_ring_poe2";

/// 그 게임의 팩에 싣는 그림. 옛 팩에는 없으므로 앱은 없는 그림을 비워 둔다.
pub fn kinds(game: Game) -> &'static [&'static str] {
    match game {
        Game::Poe1 => &[OIL, MAP, GEM, ESSENCE, RING_POE1],
        Game::Poe2 => &[EMOTION, WAYSTONE, UNCUT_GEM, RING_POE2],
    }
}

/// 그림의 데이터 팩 안 경로.
pub fn path(kind: &str) -> String {
    format!("icons/{kind}.png")
}
