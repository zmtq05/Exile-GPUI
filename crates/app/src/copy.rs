//! 여러 화면이 함께 쓰는 사용자 문구의 한 벌.
//!
//! 둘 이상의 파일에 같은 뜻으로 나오는 말과, 아래 용어를 지켜야 하는 짧은 라벨만 여기 둔다.
//! 한 화면에서만 쓰는 도움말과 설명 문장은 그 화면에 둔다. 새 문구를 적기 전에 여기 같은 뜻의 이름이 있는지 먼저 본다.
//!
//! 용어:
//! - 앱을 껐다 켜는 일은 `재시작`이라고 쓴다.
//! - 맵 완료를 재는 기능은 `맵핑 트래커`, 그 기능이 남긴 기록은 `맵 기록`이다.
//! - 지도 아이템을 읽는 창은 `지도 정보`, 모드별 판정은 `지도 모드 위험도`다.
//! - 복사 결과는 버튼 자리에서 `복사됨`, 알림과 문장에서 `복사했습니다`로 쓴다.

/// 기능과 창의 이름. 설정, 트레이, 메뉴, 창 머리줄이 같은 이름을 쓴다.
pub(crate) mod feature {
    pub const SETTINGS: &str = "설정";
    pub const GUIDE: &str = "가이드";
    pub const GUIDE_SELECT: &str = "가이드 선택";
    pub const POB_NOTES: &str = "PoB 노트";
    pub const GEM_PLAN: &str = "젬 계획";
    pub const CAMPAIGN_BONUSES: &str = "캠페인 영구 보너스";
    pub const GEM_CUT: &str = "젬 세공";
    pub const MAP_INFO: &str = "지도 정보";
    pub const MAP_TRACKER: &str = "맵핑 트래커";
    pub const CHEAT_SHEETS: &str = "치트시트";
    pub const ANOINTS: &str = "성유 / 감정";
    pub const NOTEPAD: &str = "고정 메모";
    pub const ALARM: &str = "알람";
    pub const FAST_TRAVEL: &str = "빠른 이동";
    pub const SEARCH_LISTS: &str = "검색 목록";
    pub const CALIBRATION: &str = "화면 보정";
    pub const DEBUG: &str = "디버그";
}

/// 버튼과 메뉴의 동작 이름.
pub(crate) mod action {
    pub const RESTART: &str = "재시작";
    pub const RESTART_NEW_BUILD: &str = "새 빌드로 재시작";
    pub const RESTART_NOW: &str = "지금 재시작";
    pub const RESTART_TO_APPLY: &str = "재시작해서 적용";
    pub const QUIT: &str = "종료";

    pub const CANCEL: &str = "취소";
    pub const CLOSE: &str = "닫기";
    pub const SAVE: &str = "저장";
    pub const APPLY: &str = "적용";
    pub const ADD: &str = "추가";
    pub const DELETE: &str = "삭제";
    pub const COPY: &str = "복사";
    /// 기록을 지운다. 기록을 지우지 않는 되돌리기는 `RESTORE_DEFAULTS`다.
    pub const RESET: &str = "초기화";
    pub const RESTORE_DEFAULTS: &str = "기본값으로 복원";
    pub const RELOAD: &str = "다시 읽기";
    pub const OPEN_SETTINGS_FOLDER: &str = "설정 폴더 열기";
    pub const OPEN_MAP_RUNS_FOLDER: &str = "맵 기록 폴더 열기";
}

/// 짧은 상태 표시.
pub(crate) mod status {
    pub const RESTARTING: &str = "재시작 중…";
    /// 복사 버튼 자리에 잠깐 보이는 결과.
    pub const COPIED: &str = "복사됨";
    pub const CONNECTED: &str = "연결됨";
    pub const ON: &str = "켬";
    pub const OFF: &str = "끔";
    pub const NONE: &str = "없음";
    pub const READ_ERROR: &str = "읽기 오류";
    pub const FILE_MISSING: &str = "파일 없음";
    pub const OK: &str = "정상";

    /// 지도 모드 위험도 네 단계.
    pub const RISK_CRITICAL: &str = "치명";
    pub const RISK_WARN: &str = "주의";
    pub const RISK_INFO: &str = "참고";
    pub const RISK_SAFE: &str = "무해";
}

/// 알림과 오류 문장.
pub(crate) mod notice {
    /// 무엇을 복사하다 실패했든 이 문구 하나만 쓴다.
    pub const COPY_FAILED: &str = "클립보드에 복사하지 못했습니다";
    pub const POB_COPIED: &str = "PoB 코드를 복사했습니다";

    pub const NO_POB: &str = "PoB가 없습니다";
    pub const NO_GUIDE: &str = "가이드가 없습니다";
    pub const NO_VISIBLE_STEP: &str = "현재 조건에 보이는 가이드 단계가 없습니다";
    pub const CALIBRATION_NEEDS_GAME: &str = "게임에 연결된 뒤 보정할 수 있습니다";
    pub const INPUT_HOOK_UNAVAILABLE: &str = "키 입력 감시를 쓸 수 없음";
    pub const OPEN_URL_FAILED: &str = "주소를 열지 못했습니다";
}

/// 트레이의 오버레이 토글 항목. 이름 뒤에 누르면 할 일을 괄호로 붙인다.
pub(crate) mod overlay_toggle {
    pub fn cancel_open(feature: &str) -> String {
        format!("{feature} (열기 취소)")
    }

    pub fn close(feature: &str) -> String {
        format!("{feature} (닫기)")
    }
}
