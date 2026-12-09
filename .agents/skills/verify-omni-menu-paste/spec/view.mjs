export const title = "Exile-GPUI 핵심 사용자 흐름: 옴니 키 / 검색 메뉴 / 아이템 메뉴 훅 공유";

export const colors = {
  idle: "teal",
  joining: "blue",
  search: "purple",
  item: "orange",
  background: "tan",
  broken: "pink",
};

export const state = (v) => {
  if (!v.fg) return "게임 백그라운드";
  if (v.double_activate) return "위반: 훅 이중 활성화";
  if (v.item_menu !== "closed" && (v.hook_slot === "idle" || v.hook_slot === "prep_search" || v.hook_slot === "act_search")) {
    return "위반: 아이템 메뉴 훅 해제됨";
  }
  if (v.item_menu === "waiting" && v.search_dismissal !== "none") {
    return "아이템 메뉴 대기 (구 검색 가드 잔존)";
  }
  if (v.item_menu === "waiting") return "아이템 메뉴 훅 준비";
  if (v.item_menu === "shown") return "아이템 메뉴 표시";
  if (v.search_open && v.search_dismissal === "active") return "검색 메뉴 표시 (훅 활성)";
  if (v.search_open) return "검색 메뉴 열림 (훅 준비)";
  if (v.omni === "waiting") {
    if (v.copy === "item") return "옴니 합류: 아이템 복사됨";
    if (v.copy === "empty" && v.capture === "screen") return "옴니 합류: 화면 감지됨";
    return "옴니 합류 대기";
  }
  return "게임 전경 대기";
};

export const group = (v) => {
  if (!v.fg) return "background";
  if (v.double_activate) return "broken";
  if (v.item_menu !== "closed" && (v.hook_slot === "idle" || v.hook_slot === "prep_search" || v.hook_slot === "act_search")) {
    return "broken";
  }
  if (v.item_menu !== "closed") return "item";
  if (v.search_open) return "search";
  if (v.omni === "waiting") return "joining";
  return "idle";
};

export const step = (action, from, to) => {
  // Hide universal background interrupts except from Idle to keep chart <= 20 arrows
  if (action === "LoseForeground" && state(from) !== "게임 전경 대기") return null;
  if (action === "GainForeground" && state(to) !== "게임 전경 대기") return null;
  if (action === "CloseSearchClean" && state(from) === "검색 메뉴 열림 (훅 준비)") return null;
  if (action === "ShowItemMenu" && state(from) === "아이템 메뉴 대기 (구 검색 가드 잔존)") return null;
  if (action === "CloseItemMenu" && state(from) === "위반: 아이템 메뉴 훅 해제됨") return null;

  switch (action) {
    case "PressOmni": return "옴니 키 누름";
    case "CopyArrivesItem": return "아이템 복사 완료";
    case "CopyArrivesEmpty": return "빈 복사 도착";
    case "CaptureArrives": return "화면 감지 도착";
    case "ResolveItemMenu": return "아이템 메뉴 열기";
    case "ResolveSearchMenu": return "검색 메뉴 열기";
    case "ActivateSearchDismissal": return "훅 감시 활성화";
    case "RepositionActiveSearch": return "검색 메뉴 재배치";
    case "CloseSearchClean": return "검색 메뉴 닫기";
    case "OpenChatMacroMenu": return "채팅 매크로 열기 (close_search)";
    case "SyncPanelsDisarmStaleSearch": return "패널 동기화가 구 가드 해제";
    case "ShowItemMenu": return "아이템 메뉴 표시";
    case "CloseItemMenu": return "아이템 메뉴 닫기";
    case "LoseForeground": return "전경 이탈";
    case "GainForeground": return "전경 복귀";
    default: return action;
  }
};
