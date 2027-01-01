//! 여러 화면이 함께 쓰는 사용자 문구의 한 벌.
//!
//! 둘 이상의 파일에 같은 뜻으로 나오는 말과, 아래 용어를 지켜야 하는 짧은 라벨만 여기 둔다.
//! 한 화면에서만 쓰는 도움말과 설명 문장은 그 화면에 둔다. 새 문구를 적기 전에 여기 같은 뜻의 이름이 있는지 먼저 본다.
//!
//! 용어:
//! - 1~9번 저장 칸은 `슬롯`, 지금 고른 칸은 `활성 슬롯`, 칸에 붙인 이름은 `슬롯 이름`이다.
//!   슬롯을 `가이드`나 `빌드`로 부르지 않는다.
//! - 기능 이름은 `feature`(원본은 `exile_core::names`)를 쓰고 다시 적지 않는다.
//! - 라벨과 창 이름은 `액트 가이드`, 문장은 `가이드`다. 그 오버레이와 단계·파일·진행·조건만 가리킨다.
//! - PoB에서 온 것은 `PoB`, `PoB 코드`, `스킬 세트`, `트리`라고 쓴다. 앱 UI에서 PoB나 슬롯을 `빌드`라고 부르지 않는다.
//! - `빌드`는 게임 공략 문장(치트시트, 게임 안 빌드 플래너)에만 쓴다.
//! - 앱을 껐다 켜는 일은 `재시작`이라고 쓴다.
//! - 맵 완료를 재는 기능과 그 기록은 `맵 기록`이다.
//! - 지도 아이템을 읽는 창은 `맵 정보`, 모드별 판정은 `모드 위험도`다. `지도`는 아이템에만 쓴다.
//! - 검색 기능, 그 창, 항목 하나는 `정규식`이다. 채팅 명령은 키 하나와 그 명령이 `묶음`, 한 줄이 `명령`이다.
//! - ESC를 길게 눌러 여는 격자 창은 `퀵메뉴`다.
//! - 키를 길게 누르는 동작은 설정 이름에서 `길게 누르기`로 쓴다. 버튼과 메뉴의 `길게`는 widgets가 그린다.
//! - 누르는 동안 여는 것은 `Hold`, 눌러서 열고 닫는 것은 `Toggle`이다.
//! - 단축키 라벨에는 동사가 없다. 기능 화면에서는 `단축키`, `단축키` 화면과 충돌 안내에서는 기능 이름이다.
//! - 창과 폴더는 `열기` / `닫기`, 게임 화면의 메모는 `고정` / `고정 해제`다. `표시 전환`, `보이기`, `띄우기`, `내리기`는 쓰지 않는다.
//! - 안내는 합니다체와 `~하세요`로 쓴다. `~해요`와 `~해 주세요`는 쓰지 않는다.
//! - 설정 화면의 안내와 도움말 문장은 마침표로 끝낸다. 칸에 붙는 오류, 오버레이의 안내와 알림에는 붙이지 않는다.
//! - 앱이 떠 있으면 설정 파일 키 대신 `설정 > 고급 설정 > 데이터 팩`처럼 화면 위치를 안내한다.
//! - 복사 결과는 버튼 자리에서 `복사됨`, 알림과 문장에서 `복사했습니다`로 쓴다.

use exile_core::game::Game;
use exile_core::settings::OverlayKind;

use crate::ui::widgets::{HelpText, help_text};

/// 기능 이름. core와 함께 쓰는 이름은 `exile_core::names`에 있다.
pub(crate) mod feature {
    pub use exile_core::names::*;

    pub const SETTINGS: &str = "설정";
    pub const POB_NOTES: &str = "PoB 노트";
    pub const GEM_PLAN: &str = "젬 계획";
    pub const CAMPAIGN_BONUSES: &str = "캠페인 영구 보너스";
    pub const GEM_CUT: &str = "젬 세공";
    pub const ESSENCE_TABLE: &str = "에센스 표";
    pub const CALIBRATION: &str = "화면 보정";
    pub const DEBUG: &str = "디버그";
}

pub(crate) mod display {
    use exile_core::settings::ThemePreset;

    pub const SLOT_SWITCH: &str = "자동 추적";
    pub const THEME: &str = "테마";
    pub const OPACITY: &str = "전체 불투명도";

    pub fn skill_set_title(title: &str, original_index: usize) -> std::borrow::Cow<'_, str> {
        if title.trim().is_empty() {
            format!("스킬 세트 {}", original_index + 1).into()
        } else {
            title.into()
        }
    }

    pub fn preset_name(preset: ThemePreset) -> &'static str {
        match preset {
            ThemePreset::Carbon => "Carbon",
            ThemePreset::Obsidian => "Obsidian",
        }
    }
}

/// 창 묶음이 함께 바꾸는 창들.
pub fn scope_help(kind: OverlayKind) -> Option<HelpText> {
    match kind {
        OverlayKind::ItemMenu => Some(help_text!("퀵메뉴, 젬 링크, 채팅 명령 메뉴에도 적용")),
        OverlayKind::Guide => Some(help_text!("슬롯 선택, 이미지 가이드, 지역 배치도에도 적용")),
        OverlayKind::PobNotes
        | OverlayKind::Notepad
        | OverlayKind::Search
        | OverlayKind::CheatSheet
        | OverlayKind::Anoints
        | OverlayKind::MapInfo
        | OverlayKind::MapTracker
        | OverlayKind::Lab
        | OverlayKind::EssenceTable
        | OverlayKind::GemCut
        | OverlayKind::Acquire
        | OverlayKind::Notices
        | OverlayKind::PriceCheck => None,
    }
}

pub fn overlay_name(kind: OverlayKind, game: Game) -> &'static str {
    match kind {
        OverlayKind::Guide => feature::ACT_GUIDE,
        OverlayKind::PobNotes => feature::POB_NOTES,
        OverlayKind::Notepad => feature::MEMO_AND_ALARM,
        OverlayKind::Search => feature::REGEX,
        OverlayKind::ItemMenu => feature::ITEM_MENU_GROUP,
        OverlayKind::CheatSheet => feature::CHEAT_SHEETS,
        OverlayKind::Anoints => feature::anoints(game),
        OverlayKind::MapInfo => feature::MAP_INFO,
        OverlayKind::MapTracker => feature::MAP_TRACKER,
        OverlayKind::Lab => "미궁",
        OverlayKind::EssenceTable => feature::ESSENCE_TABLE,
        OverlayKind::GemCut => feature::GEM_CUT,
        OverlayKind::Acquire => feature::ACQUIRE,
        OverlayKind::Notices => "알림",
        OverlayKind::PriceCheck => "시세",
    }
}

pub(crate) mod action {
    pub const RESTART: &str = "재시작";
    pub const RESTART_NOW: &str = "지금 재시작";
    pub const RESTART_TO_APPLY: &str = "재시작해서 적용";
    pub const QUIT: &str = "종료";

    pub const CANCEL: &str = "취소";
    pub const CANCEL_ALL: &str = "모두 취소";
    pub const RELEASES: &str = "릴리스 페이지";
    pub const CLOSE: &str = "닫기";
    pub const DONE: &str = "완료";
    pub const RESET_GUIDE: &str = "기본 가이드로 되돌리기";
    pub const SAVE: &str = "저장";
    pub const APPLY: &str = "적용";
    pub const SAVE_AGAIN: &str = "다시 저장";
    pub const USE_FILE_LIST: &str = "파일의 목록 사용";
    pub const KEEP_EDITING: &str = "편집 계속";
    pub const REVERT: &str = "되돌리기";
    pub const ADD: &str = "추가";
    pub const CLEAR: &str = "비우기";
    pub const START: &str = "시작";
    pub const BACK: &str = "뒤로";
    pub const PAUSE: &str = "일시정지";
    pub const RESUME: &str = "계속";
    pub const TURN_OFF: &str = "끄기";
    pub const DELETE: &str = "삭제";
    pub const COPY: &str = "복사";
    pub const COPY_REGEX: &str = "정규식 복사";
    /// 기록을 지운다. 기록을 지우지 않는 되돌리기는 `RESTORE_DEFAULTS`다.
    pub const RESET: &str = "초기화";
    pub const RESTORE_DEFAULTS: &str = "기본값으로 복원";
    pub const RELOAD: &str = "다시 읽기";
    pub const OPEN_SETTINGS_FOLDER: &str = "설정 폴더 열기";
    pub const ADD_IN_SETTINGS: &str = "설정에서 추가";
    pub const OPEN_ADVANCED_SETTINGS: &str = "고급 설정 열기";
    pub const OPEN_MAP_RUNS_FOLDER: &str = "맵 기록 폴더 열기";
}

/// 단축키 칸.
pub(crate) mod hotkey {
    pub const ASSIGN: &str = "단축키 지정";
    pub const ESSENCE_HOLD: &str = "길게 눌러 효과 표 보기";
    pub const WHILE_HELD: &str = "누르는 동안 표시";
    pub const PRESS: &str = "키를 누르세요";
    pub const CANCEL: &str = "ESC 취소";
    /// ESC도 받는 칸에서.
    pub const CANCEL_OUTSIDE: &str = "바깥을 클릭하면 취소";
    pub const UNSUPPORTED: &str = "지원하지 않는 키";
    /// 키를 정하지 않은 퀵메뉴를 여는 방법.
    pub const ESC_HOLD: &str = "ESC 길게";

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum HoldKind {
        Long,
        WhileHeld,
        Menu,
    }

    pub enum HintPart<'a> {
        Text(&'a str),
        Keys(&'a str),
        Hold {
            key: &'a str,
            binding: &'a str,
            kind: HoldKind,
        },
    }

    pub const MENU_HOLD: HintPart<'static> = HintPart::Hold {
        key: "ESC",
        binding: "ESC",
        kind: HoldKind::Menu,
    };

    pub fn hint_text(parts: &[HintPart<'_>]) -> String {
        parts
            .iter()
            .map(|part| match part {
                HintPart::Text(text) | HintPart::Keys(text) => *text,
                HintPart::Hold { key, .. } => *key,
            })
            .collect()
    }

    /// Hotkey::label()에서 누른 키와 바로 뗄 보조 키를 구분한다. 숫자패드의 +는 NumAdd다.
    pub fn hold_hint<'a>(label: &'a str, action: &'a str, kind: HoldKind) -> Vec<HintPart<'a>> {
        use HintPart::{Hold, Keys, Text};
        let mut parts = Vec::new();
        let key = if let Some((modifiers, key)) = label.rsplit_once('+') {
            parts.extend([
                Keys(label),
                Text(" 누른 뒤 "),
                Keys(modifiers),
                Text("만 바로 떼고 "),
            ]);
            key
        } else {
            label
        };
        parts.extend([
            Hold {
                key,
                binding: label,
                kind,
            },
            Text(" "),
            Text(action),
        ]);
        parts
    }
}

pub(crate) mod status {
    pub const RESTARTING: &str = "재시작 중…";
    pub const COPIED: &str = "복사됨";
    pub const CONNECTED: &str = "연결됨";
    pub const ON: &str = "켬";
    pub const OFF: &str = "끔";
    pub const NONE: &str = "없음";
    pub const NO_RESULTS: &str = "검색 결과 없음";
    pub const INPUT_STOPPED: &str = "입력 멈춤";
    pub const STOCK_LOCKED: &str = "재고 잠김";
    pub const REPEATING: &str = "반복";
    pub const READ_ERROR: &str = "읽기 오류";
    pub const FILE_MISSING: &str = "파일 없음";
    pub const SEARCH_UNAVAILABLE: &str = "지금은 검색어를 입력할 수 없습니다";
    pub const NO_CHARACTER: &str = "캐릭터 없음";
    pub const OK: &str = "정상";

    pub const RISK_CRITICAL: &str = "치명";
    pub const RISK_WARN: &str = "주의";
    pub const RISK_INFO: &str = "참고";
    pub const RISK_SAFE: &str = "무해";
}

pub(crate) mod notice {
    use super::Game;

    pub(crate) const DOWNLOADING: &str = "다운로드 중";
    pub const SEARCH_LEVEL_UNKNOWN: &str = "캐릭터 레벨을 확인할 수 없습니다. 현재 캐릭터의 슬롯을 선택하세요. 레벨 기록이 없으면 다음 레벨업 뒤에 다시 시도하세요";
    pub const MAP_NOTES_READ_ONLY: &str =
        "앱 상태를 저장할 수 없어 새 맵 메모를 추가할 수 없습니다.";

    pub fn guide_reset_incomplete(acts: &str) -> String {
        format!(
            "{acts}을 되돌렸지만 가이드에 오류가 남아 있습니다. 이전 사본은 backup 폴더에 있습니다"
        )
    }

    pub fn no_map_info(game: Game) -> &'static str {
        match game {
            Game::Poe1 => "다시 볼 지도가 없습니다. 먼저 지도 위에서 스마트키를 누르세요",
            Game::Poe2 => "다시 볼 경로석이 없습니다. 먼저 경로석 위에서 스마트키를 누르세요",
        }
    }

    pub fn map_summary_label(game: Game) -> &'static str {
        match game {
            Game::Poe1 => "지도 요약을",
            Game::Poe2 => "경로석 요약을",
        }
    }

    pub fn list_changed(label: &str) -> String {
        format!("settings.toml에서 ‘{label}’ 목록이 바뀌어 저장하지 않았습니다.")
    }
    pub const FILE_CHANGED_AGAIN: &str = "설정 파일이 다시 바뀌었습니다. 편집 내용은 그대로입니다. 다시 저장해 변경 내용을 확인하세요.";
    pub const NEEDS_RESTART: &str = "일부 설정은 재시작 후 적용됩니다.";
    pub const GAME_SWITCH_FAILED: &str = "게임을 전환하려 했지만 앱을 재시작하지 못했습니다";
    pub const NOT_SAVED: &str = "저장하지 못한 설정이 있습니다.";
    pub const HEX_COLOR_FORMAT: &str = "16진수 6자리 입력\n예시 00FF00";
    pub const INVALID_NOT_SAVED: &str =
        "오류가 있는 설정은 저장하지 않았습니다. 고치면 저장됩니다.";
    pub const CONDITIONAL_LIST_UNIVERSAL: &str = "조건이 있는 목록은 범용으로 복제할 수 없습니다";
    pub const FINISH_MAP_NOTE: &str = "맵 기록에서 입력한 메모를 추가하거나 지우세요.";
    pub const PASTE_FAILED: &str = "붙여넣지 못했습니다. 다시 붙여넣거나 입력한 내용을 수정하세요.";
    /// 무엇을 복사하다 실패했든 이 문구 하나만 쓴다.
    pub const COPY_FAILED: &str = "클립보드에 복사하지 못했습니다";
    pub const CLIPBOARD_READ_FAILED: &str = "클립보드를 읽지 못했습니다. 다시 시도하세요.";
    pub const RESTORE_FAILED: &str = "클립보드 내용을 복원하지 못했습니다";
    pub const RETRY_CLIPBOARD_NOTE: &str =
        "메모를 붙이지 않았습니다. 잠시 후 원하는 글을 다시 복사하고 누르세요";
    pub const STACK_COUNT_UNREAD: &str = "중첩 개수를 읽지 못해 재고를 바꾸지 않았습니다";
    pub const POB_COPIED: &str = "PoB 코드를 복사했습니다";

    pub const CONFIRM_GEM_SLOT: &str = "젬 정보를 보려면 먼저 현재 캐릭터의 슬롯을 선택하세요";
    pub const CONFIRM_ACQUISITION_SLOT: &str =
        "젬 획득 기록을 바꾸려면 현재 캐릭터의 슬롯을 선택하세요";
    pub const CONFIRM_GEAR_SLOT: &str =
        "장착 장비를 저장하려면 먼저 현재 캐릭터의 슬롯을 선택하세요";
    pub const GEAR_SAVED: &str = "장착 장비로 저장했습니다";
    pub const GEAR_CLEARED: &str = "저장한 장착 장비를 지웠습니다";
    pub const NO_POB: &str = "PoB가 없습니다";
    pub const NO_SLOT: &str = "슬롯이 없습니다";
    pub const NO_VISIBLE_STEP: &str = "현재 조건에 보이는 가이드 단계가 없습니다";
    pub const UNIVERSAL_DISABLED: &str =
        "범용 정규식이 꺼져 있습니다. 설정 > 정규식에서 범용 정규식을 켜세요";
    pub const NO_UNIVERSAL_REGEX: &str =
        "범용 정규식이 없습니다. 설정 > 정규식에서 범용 정규식을 추가하세요";
    pub const CALIBRATION_NEEDS_GAME: &str = "게임에 연결된 뒤 보정할 수 있습니다";
    pub const CALIBRATION_NEEDS_LIST: &str = "목록을 켜야 보정 가능";
    pub const CAPTURE_FAILED: &str =
        "게임 화면을 캡처하지 못했습니다. 게임 창을 활성화하고 다시 시도하세요";
    pub const SETTINGS_FOLDER_OPEN_FAILED: &str =
        "설정 폴더를 열지 못했습니다. 폴더 접근 권한을 확인하세요";
    pub const RELEASES_OPEN_FAILED: &str =
        "릴리스 페이지를 열지 못했습니다. 기본 브라우저 설정을 확인하세요";
    pub const SETTINGS_OPEN_FAILED: &str = "설정 창을 열지 못했습니다. 다시 시도하세요";
    pub const SETTINGS_UPDATE_PAUSED: &str =
        "설정을 읽지 못해 데이터 팩 갱신을 보류했습니다. settings.toml을 고친 뒤 다시 시도하세요";
    pub const GUIDE_UPDATE_PAUSED: &str = "데이터 팩 갱신을 보류했습니다. 가이드와 백업을 데이터 팩 밖으로 옮긴 뒤 settings.toml의 guide_dir 또는 기본 폴더 연결을 확인하세요";
    pub const GUIDE_IN_DATAPACK: &str = "사용자 가이드 폴더는 데이터 팩 밖에 지정하세요. 팩을 갱신하면 가이드와 백업이 지워질 수 있습니다.";
    pub const INPUT_HOOK_UNAVAILABLE: &str = "키 입력 감시를 쓸 수 없음";
    /// 첫 연결 알림에서, 퀵메뉴 키를 정하지 않았을 때.
    pub const QUICK_MENU_BY_ESC: &str = "ESC를 길게 누르면 퀵메뉴가 열립니다";
    pub const OPEN_URL_FAILED: &str = "주소를 열지 못했습니다";

    /// 목록이 가득 차 잠근 입력 칸 안에 적는다.
    pub const COMMANDS_FULL: &str = "명령 9개를 모두 채웠습니다";
    pub const MAP_NOTES_FULL: &str = "메모 8개를 모두 채웠습니다";
    pub const TIMERS_FULL: &str = "타이머 12개를 모두 채웠습니다";

    #[test]
    fn full_list_copy_matches_the_limits() {
        use exile_core::{
            chat_macros::MAX_CHAT_COMMANDS, map_tracker::MAX_MAP_NOTES, notepad::MAX_SAVED_TIMERS,
        };
        for (text, max) in [
            (COMMANDS_FULL, MAX_CHAT_COMMANDS),
            (MAP_NOTES_FULL, MAX_MAP_NOTES),
            (TIMERS_FULL, MAX_SAVED_TIMERS),
        ] {
            assert!(text.contains(&format!(" {max}개를")), "{text}");
        }
    }
}

/// 이름을 붙인 것의 메뉴에 나오는 항목 이름.
pub(crate) mod menu {
    pub fn travel_name(command: &str) -> Option<&'static str> {
        Some(match command {
            "/hideout" => "은신처",
            "/kingsmarch" => "킹스마치",
            "/monastery" => "수도원",
            "/menagerie" => "야수관",
            "/heist" => "도둑 항구",
            "/sanctum" => "금지된 성역",
            "/delve" => "광산 야영지",
            "/guild" => "길드 은신처",
            _ => return None,
        })
    }

    pub const MOVE_UP: &str = "위로 이동";
    pub const MOVE_DOWN: &str = "아래로 이동";
    pub const PIN_NOTE: &str = "화면에 고정";
    pub const UNPIN_NOTE: &str = "고정 해제";
    pub const PIN: &str = "고정";
    pub const UNTITLED_NOTE: &str = "제목 없음";
    pub const ENABLE: &str = "켜기";
    pub const DISABLE: &str = "끄기";
    pub const RENAME: &str = "이름 변경";
    pub const DUPLICATE: &str = "복제";
    pub const DEFAULT_VALUE: &str = "기본값";
    pub const DELETE_HOLD: &str = "삭제";
    pub const SLOT_DUPLICATE: &str = "새 슬롯에 복제";
    pub const COPY_POB: &str = "PoB 코드 복사";
    pub const NEW_CHARACTER_HOLD: &str = "새 캐릭터로 시작";
}

pub(crate) mod preset {
    pub const NEW: &str = "새 프리셋";
    pub const RESET_HOLD: &str = "기본값으로 복원";
    pub const NAME_PLACEHOLDER: &str = "프리셋 이름";
    pub const MAP_MODS_TITLE: &str = super::feature::MOD_RISK;
    pub const BETRAYAL_TITLE: &str = "배신 보상 순위 프리셋";
}

pub(crate) mod stash_history {
    pub const TITLE: &str = "7일 변동률";
    pub const LATEST: &str = "최근";
    pub const HIGH: &str = "최고";
    pub const LOW: &str = "최저";
    pub const ZERO: &str = "0%";
}

pub(crate) mod stash_bookmark {
    pub const AVERAGE: &str = "평균";
    pub const TOTAL: &str = "합계";
}
