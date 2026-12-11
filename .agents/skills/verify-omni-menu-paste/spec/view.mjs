export const title = "옴니 키와 메뉴 닫기";

export const state = ({m, fg, live, fault}) => {
  if (fault !== "none") return `검증 규칙 위반 (${fault})`;
  if (!fg) return "게임 비활성";
  if (!live) return "다른 창이 활성화됨";
  if (m.esc === "shown") return "ESC 메뉴 표시";
  if (m.esc === "prepared") return "ESC 메뉴 준비";
  if (m.menu === "itemWaiting") return "아이템 메뉴 준비";
  if (m.menu === "item") return "아이템 메뉴 표시";
  if (m.menu === "search") return "검색 메뉴 표시";
  if (m.menu === "mapWaiting") return "지도 정보 준비";
  if (m.menu === "map") return "지도 정보 표시";
  if (m.calibration) return "보정 화면 캡처 중";
  if (m.join !== "idle") {
    if (m.copy === "empty" && m.cap === "none") return "화면 캡처 대기";
    if (m.copy === "none" && m.cap === "screen") return "아이템 복사 대기";
    return "아이템 복사 및 화면 캡처 중";
  }
  return "옴니 키 입력 대기";
};

const labels = {
  PressOmni: "옴니 키 누름",
  CopyItem: "아이템 복사 성공",
  CopyEmpty: "아이템을 읽지 못함",
  CaptureScreen: "화면 캡처 완료",
  OtherCopy: "복사 결과 처리",
  CaptureError: "화면 캡처 실패",
  ReleaseOmni: "누르기 시간 판정",
  OmniDeadline: "길게 누르기 완료",
  ShowItemMenu: "아이템 메뉴 표시 준비 완료",
  OutsideClick: "메뉴 바깥 클릭 [클릭 감시 중]",
  EscapeDismiss: "ESC 누름 [닫기 키 감시 중]",
  PickMenu: "항목 선택",
  CursorExit: "커서가 검색 메뉴를 벗어남 [한 번 들어간 뒤]",
  OpenChatMacroMenu: "채팅 매크로 키 길게 누름",
  ItemPlacementFailed: "아이템 메뉴 배치 실패",
  CloseSearchHeader: "검색 메뉴 닫기 버튼 누름",
  LivePidLost: "다른 창으로 전환",
  LoseForeground: "게임 메뉴 정리",
  GainForeground: "게임으로 복귀",
  BeginCalibration: "보정 화면 캡처 요청",
  FinishCalibration: "보정 화면 캡처 응답",
  ReloadSearch: "검색 목록 다시 읽음",
  MapLinks: "지도 정보에서 링크 열기",
  PlaceMap: "지도 정보 배치 완료",
  MapHookFailed: "클릭 감시 없이 지도 정보 표시",
  OpenEscapeWidget: "ESC 길게 누름",
  ShowEscapeWidget: "ESC 메뉴 배치 완료",
  CloseEscapeWidget: "ESC 메뉴 닫기",
  EscapePlacementFailed: "ESC 메뉴 배치 실패",
};

export function step(action, from, to) {
  if (action === "Press") {
    return from.m.menu === "search" ? "옴니 키로 검색 메뉴 닫기" : labels.PressOmni;
  }
  if (action === "CopyResult") {
    if (to.m.menu === "search") return "캡처한 화면으로 검색 열기 [아이템을 읽지 못함]";
    if (to.m.menu === "itemWaiting") return labels.CopyItem;
    return labels.CopyEmpty;
  }
  if (action === "CaptureResult") return labels.CaptureScreen;
  return labels[action] ?? "메뉴 상태 갱신";
}
