export const title = "만능 키와 메뉴 닫기";

export const state = ({m, fg, live, fault}) => {
  if (fault !== "none") return `검증 규칙 위반 (${fault})`;
  if (!fg) return "게임 비활성";
  if (!live) return "다른 창이 활성화됨";
  if (m.delay?.enabled && !Object.values(m.delay.second).includes("none")) return "ESC 닫기 요청 두 건 대기";
  if (m.delay?.enabled && m.delay.pending !== "none") return "ESC로 고른 창 닫기 대기";
  if (m.esc === "shown") return "빠른 메뉴 표시";
  if (m.esc === "prepared") return "빠른 메뉴 준비";
  if (m.menu === "itemWaiting") return "아이템 메뉴 준비";
  if (m.menu === "item") return "아이템 메뉴 표시";
  if (m.menu === "search") return "검색 메뉴 표시";
  if (m.menu === "mapWaiting") return "맵 정보 준비";
  if (m.menu === "map") return "맵 정보 표시";
  if (m.calibration) return "보정 화면 캡처 중";
  if (m.join !== "idle") {
    if (m.copy === "empty" && m.cap === "none") return "화면 캡처 대기";
    if (m.copy === "none" && m.cap !== "none") return "아이템 복사 대기";
    if (m.copy === "gem" || (m.copy === "empty" && m.cap !== "none")) return "누르기 시간 판정 대기";
    return "아이템 복사 및 화면 캡처 중";
  }
  return "만능 키 입력 대기";
};

const labels = {
  DelayShow: "창을 게시하고 열기 번호를 갱신",
  DelayPress: "현재 ESC 대상 선택 또는 전송 거절",
  DelayWithdraw: "앞선 요청과 별도로 창 닫기",
  DelayDeliver: "종류와 열기 번호가 일치하는 창만 닫기",
  PressOmni: "만능 키 누름",
  CopyItem: "아이템 복사 성공",
  CopyEmpty: "아이템을 읽지 못함",
  CaptureScreen: "화면 캡처 완료",
  CaptureSingle: "검색 결과 한 건 감지",
  CopyService: "복사 결과 처리",
  Completion: "화면 또는 누름 판정 수신",
  StaleReply: "이전 요청이나 중복 응답 무시",
  RejectedPick: "유효하지 않은 선택 무시",
  OtherCopy: "복사 결과 처리",
  CaptureDirect: "패시브 트리, 배신, 룬형성 화면 감지",
  CaptureError: "화면 캡처 실패",
  ReleaseOmni: "누르기 시간 판정",
  OmniDeadline: "길게 누르기 완료",
  ShowItemMenu: "아이템 메뉴 표시 준비 완료",
  OutsideClick: "메뉴 바깥 클릭 [클릭 감시 중]",
  SurfaceEscape: "열기 번호와 대상 창을 확인해 ESC 전달",
  IgnoreSurface: "닫기 대상이 아니어서 현재 창 유지",
  EscapeDismiss: "ESC 누름 [맨 앞 메뉴]",
  PickMenu: "항목 선택",
  CursorExit: "커서가 검색 메뉴를 벗어남 [한 번 들어간 뒤]",
  OpenChatMacroMenu: "채팅 명령 키 길게 누름",
  ItemPlacementFailed: "아이템 메뉴 배치 실패",
  CloseSearchHeader: "검색 메뉴 닫기 버튼 누름",
  LivePidLost: "다른 창으로 전환",
  LoseForeground: "게임 메뉴 정리",
  GainForeground: "게임으로 복귀",
  BeginCalibration: "보정 화면 캡처 요청",
  FinishCalibration: "보정 화면 캡처 응답",
  ReloadSearch: "검색 목록 다시 읽음",
  MapLinks: "맵 정보에서 링크 열기",
  RecallMap: "맵 정보 다시 보기 키 누름",
  FailedRecall: "맵 정보 열기 실패",
  MapWithoutLinks: "링크를 열지 않고 맵 정보 닫기",
  StaleLinks: "이전 맵 정보의 요청 무시",
  LongEscapeKey: "길게 누른 ESC 전달 전에 창 재확인",
  HoldMap: "키를 누르는 동안 맵 정보 보기",
  ReleaseHoldMap: "키를 떼어 맵 정보 닫기",
  PlaceMap: "맵 정보 배치 완료",
  MapHookFailed: "클릭 감시 없이 맵 정보 표시",
  OpenEscapeWidget: "ESC 길게 누름 또는 빠른 메뉴 키 누름",
  ShowEscapeWidget: "빠른 메뉴 배치 완료",
  CloseEscapeWidget: "빠른 메뉴 닫기",
  EscapePlacementFailed: "빠른 메뉴 배치 실패",
};

export function step(action, from, to) {
  if (action === "Press") {
    return from.m.menu === "search" ? "만능 키로 검색 메뉴 닫기" : labels.PressOmni;
  }
  if (action === "CopyResult") {
    if (to.m.menu === "search") return "캡처한 화면으로 검색 열기 [아이템을 읽지 못함]";
    if (to.m.menu === "itemWaiting") return labels.CopyItem;
    return labels.CopyEmpty;
  }
  if (action === "CaptureResult") return labels.CaptureScreen;
  return labels[action] ?? "메뉴 상태 갱신";
}
