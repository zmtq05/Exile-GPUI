//! 기능 이름의 한 벌. 사람에게 보이는 글은 이 상수를 쓰고 이름을 다시 적지 않는다.
//! `concat!`에 넣는 이름은 같은 이름의 매크로도 둔다.

use crate::game::Game;

macro_rules! names {
    ($($(#[$doc:meta])* $constant:ident = $macro:ident: $name:literal;)+) => {
        $(
            $(#[$doc])*
            pub const $constant: &str = $name;
            macro_rules! $macro {
                () => {
                    $name
                };
            }
            pub(crate) use $macro;
        )+
    };
}

names! {
    HOLD_VIEW = hold_view: "모아 보기";
    MAP_INFO = map_info: "맵 정보";
    MAP_TRACKER = map_tracker: "맵 기록";
    MAP_EVENTS = map_events: "맵 이벤트 알림";
    OMNI_KEY = omni_key: "만능 키";
    STICKY_NOTE = sticky_note: "스티커 메모";
    ALARM = alarm: "알람";
    GUIDE_HINT = guide_hint: "그림 힌트";
    ZONE_LAYOUT = zone_layout: "지역 배치도";
    CHAT_COMMANDS = chat_commands: "채팅 명령";
}

pub const ACT_GUIDE: &str = "액트 가이드";
pub const MEMO: &str = "메모";
/// `메모 / 알람` 창 묶음.
pub const MEMO_AND_ALARM: &str = "메모 / 알람";
/// 검색 기능, 그 창, 항목 하나.
pub const REGEX: &str = "정규식";
pub const UNIVERSAL_REGEX: &str = "범용 정규식";
/// 글꼴과 불투명도를 함께 바꾸는 창 묶음.
pub const ITEM_MENU_GROUP: &str = "메뉴 / 젬 링크";
pub const ITEM_LINK: &str = "아이템 링크";
pub const ITEM_INFO: &str = "아이템 정보";
/// 마지막으로 확인한 지도의 맵 정보를 다시 여는 단축키와 그 설정 구역.
pub const MAP_RECALL: &str = "마지막 맵 다시 보기";
pub const MOD_RISK: &str = "모드 위험도";
pub const SLOT: &str = "슬롯";
pub const QUICK_NOTE: &str = "빠른 메모";
pub const RUNE_PRICES: &str = "룬형성 시세";
pub const STASH_PRICES: &str = "보관함 시세";
pub const ACQUIRE: &str = "젬 획득";
pub const CHEAT_SHEETS: &str = "치트시트";
pub const QUICK_MENU: &str = "빠른 메뉴";
pub const SETTINGS_WINDOW: &str = "설정 창";
pub const SLOT_SELECT: &str = "슬롯 선택";
pub const GEM_LINKS: &str = "젬 링크";
pub const DEBUG_PANEL: &str = "디버그 패널";

/// 채팅 명령에서 키 하나와 그 명령들.
pub const CHAT_GROUPS: [&str; 9] = [
    "채팅 묶음 1",
    "채팅 묶음 2",
    "채팅 묶음 3",
    "채팅 묶음 4",
    "채팅 묶음 5",
    "채팅 묶음 6",
    "채팅 묶음 7",
    "채팅 묶음 8",
    "채팅 묶음 9",
];

pub const fn anoints(game: Game) -> &'static str {
    match game {
        Game::Poe1 => "성유 조합",
        Game::Poe2 => "감정 조합",
    }
}
